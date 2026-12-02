use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

const BLOCK_SIZE: usize = 4 * 1024 * 1024; // 4 MiB standard Electron ASAR integrity block size

pub struct AsarArchive {
    pub raw: Vec<u8>,
    pub header: Value,
    pub data_offset: usize,
}

#[derive(Debug, Clone)]
pub struct RepackStats {
    pub replaced_count: usize,
    pub preserved_count: usize,
    pub unpacked_count: usize,
    pub total_bytes: usize,
}

impl AsarArchive {
    /// Fast header-only open + seek read of a single packed entry without loading the entire 50 MB ASAR.
    pub fn read_single_fast(path: &Path, logical_path: &str) -> Result<Option<Vec<u8>>, String> {
        let mut file = File::open(path)
            .map_err(|e| format!("No se pudo abrir '{}': {}", path.display(), e))?;
        let (header, data_offset) = read_header_only(&mut file)?;
        read_entry_from_file(&mut file, &header, data_offset, logical_path)
    }

    /// Fast header-only scan for the first packed file matching `prefix` and `suffix`, then seek-reads it.
    pub fn read_first_matching_fast(
        path: &Path,
        prefix: &str,
        suffix: &str,
    ) -> Result<Option<Vec<u8>>, String> {
        let mut file = File::open(path)
            .map_err(|e| format!("No se pudo abrir '{}': {}", path.display(), e))?;
        let (header, data_offset) = read_header_only(&mut file)?;
        let mut paths = Vec::new();
        collect_paths(&header, "", &mut paths);
        for p in paths {
            if p.starts_with(prefix) && p.ends_with(suffix) {
                return read_entry_from_file(&mut file, &header, data_offset, &p);
            }
        }
        Ok(None)
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let raw = fs::read(path)
            .map_err(|e| format!("No se pudo leer '{}': {}", path.display(), e))?;
        Self::from_bytes(raw)
    }

    pub fn from_bytes(raw: Vec<u8>) -> Result<Self, String> {
        if raw.len() < 16 {
            return Err("Archivo ASAR demasiado corto (< 16 bytes)".into());
        }
        let outer_payload_size = u32::from_le_bytes(raw[0..4].try_into().unwrap()) as usize;
        if outer_payload_size != 4 {
            return Err(format!(
                "Encabezado ASAR inválido (outer_payload_size = {})",
                outer_payload_size
            ));
        }
        let header_pickle_size = u32::from_le_bytes(raw[4..8].try_into().unwrap()) as usize;
        let json_byte_len = u32::from_le_bytes(raw[12..16].try_into().unwrap()) as usize;
        let data_offset = 8usize
            .checked_add(header_pickle_size)
            .ok_or("Overflow en data_offset de ASAR")?;

        if 16 + json_byte_len > raw.len() || data_offset > raw.len() {
            return Err("Encabezado ASAR truncado o corrupto".into());
        }

        let header_str = std::str::from_utf8(&raw[16..16 + json_byte_len])
            .map_err(|e| format!("Header JSON ASAR no es UTF-8 válido: {}", e))?;
        let header: Value = serde_json::from_str(header_str)
            .map_err(|e| format!("Error parseando header JSON ASAR: {}", e))?;

        Ok(Self {
            raw,
            header,
            data_offset,
        })
    }

    /// List all packed (non-unpacked, non-symlink) regular file logical paths.
    pub fn list_packed_files(&self) -> Vec<String> {
        let mut out = Vec::new();
        collect_paths(&self.header, "", &mut out);
        out
    }

    /// Read a packed file's bytes by forward-slash logical path.
    pub fn read_file(&self, logical_path: &str) -> Option<&[u8]> {
        let mut cur = &self.header;
        for seg in logical_path.split('/') {
            cur = cur.get("files")?.get(seg)?;
        }
        if cur.get("unpacked").and_then(|v| v.as_bool()).unwrap_or(false) {
            return None;
        }
        let offset: usize = cur.get("offset")?.as_str()?.parse().ok()?;
        let size: usize = cur.get("size")?.as_u64()? as usize;
        let start = self.data_offset.checked_add(offset)?;
        let end = start.checked_add(size)?;
        self.raw.get(start..end)
    }

    /// Surgically repack this ASAR archive to `dst_path`, replacing only the entries present in
    /// `replacements` and preserving every other file, symlink, executable flag, and `unpacked: true`
    /// entry byte-for-byte. Writes atomically via a `.tmp` file and verifies integrity before rename.
    pub fn repack_to(
        &self,
        dst_path: &Path,
        replacements: &HashMap<String, Vec<u8>>,
    ) -> Result<RepackStats, String> {
        // Verify every replacement key exists in the source archive
        for key in replacements.keys() {
            if self.read_file(key).is_none() {
                return Err(format!(
                    "La ruta a parchear '{}' no existe como archivo empaquetado en el ASAR",
                    key
                ));
            }
        }

        let mut chunks: Vec<&[u8]> = Vec::new();
        let mut current_offset: usize = 0;
        let mut stats = RepackStats {
            replaced_count: 0,
            preserved_count: 0,
            unpacked_count: 0,
            total_bytes: 0,
        };

        let new_header = clone_and_patch_node(
            &self.header,
            "",
            &self.raw,
            self.data_offset,
            replacements,
            &mut chunks,
            &mut current_offset,
            &mut stats,
        )?;

        let header_json_bytes = serde_json::to_vec(&new_header)
            .map_err(|e| format!("Error serializando nuevo header ASAR: {}", e))?;
        let aligned_json_len = (header_json_bytes.len() + 3) & !3;
        let header_pickle_payload_size = 4 + aligned_json_len;
        let header_pickle_size = 4 + header_pickle_payload_size;

        let mut prefix = vec![0u8; 16 + aligned_json_len];
        prefix[0..4].copy_from_slice(&4u32.to_le_bytes());
        prefix[4..8].copy_from_slice(&(header_pickle_size as u32).to_le_bytes());
        prefix[8..12].copy_from_slice(&(header_pickle_payload_size as u32).to_le_bytes());
        prefix[12..16].copy_from_slice(&(header_json_bytes.len() as u32).to_le_bytes());
        prefix[16..16 + header_json_bytes.len()].copy_from_slice(&header_json_bytes);

        if let Some(parent) = dst_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("No se pudo crear directorio '{}': {}", parent.display(), e))?;
        }

        let tmp_path = dst_path.with_extension("asar.tmp");
        {
            let file = File::create(&tmp_path)
                .map_err(|e| format!("No se pudo crear '{}': {}", tmp_path.display(), e))?;
            let mut writer = BufWriter::with_capacity(1024 * 1024, file);
            writer
                .write_all(&prefix)
                .map_err(|e| format!("Error escribiendo header ASAR: {}", e))?;
            for chunk in &chunks {
                if !chunk.is_empty() {
                    writer
                        .write_all(chunk)
                        .map_err(|e| format!("Error escribiendo contenido ASAR: {}", e))?;
                }
            }
            writer
                .flush()
                .map_err(|e| format!("Error finalizando archivo ASAR: {}", e))?;
        }

        // Self-verify the written .tmp ASAR before replacing the real file
        verify_repacked_asar(&tmp_path, replacements)?;

        // Atomically swap into place
        if dst_path.exists() {
            fs::remove_file(dst_path).map_err(|e| {
                let _ = fs::remove_file(&tmp_path);
                format!(
                    "No se pudo reemplazar '{}' (¿ATK HUB sigue abierto?): {}",
                    dst_path.display(),
                    e
                )
            })?;
        }
        fs::rename(&tmp_path, dst_path).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            format!(
                "No se pudo mover '{}' a '{}': {}",
                tmp_path.display(),
                dst_path.display(),
                e
            )
        })?;

        stats.total_bytes = prefix.len() + current_offset;
        Ok(stats)
    }
}

fn read_header_only(file: &mut File) -> Result<(Value, usize), String> {
    let mut head16 = [0u8; 16];
    file.read_exact(&mut head16)
        .map_err(|e| format!("Error leyendo header ASAR: {}", e))?;
    let outer = u32::from_le_bytes(head16[0..4].try_into().unwrap()) as usize;
    if outer != 4 {
        return Err(format!("Encabezado ASAR inválido (outer={})", outer));
    }
    let header_pickle_size = u32::from_le_bytes(head16[4..8].try_into().unwrap()) as usize;
    let json_byte_len = u32::from_le_bytes(head16[12..16].try_into().unwrap()) as usize;
    let data_offset = 8usize
        .checked_add(header_pickle_size)
        .ok_or("Overflow en data_offset")?;
    let mut json_buf = vec![0u8; json_byte_len];
    file.read_exact(&mut json_buf)
        .map_err(|e| format!("Error leyendo JSON de header ASAR: {}", e))?;
    let header: Value = serde_json::from_slice(&json_buf)
        .map_err(|e| format!("Header JSON ASAR inválido: {}", e))?;
    Ok((header, data_offset))
}

fn read_entry_from_file(
    file: &mut File,
    header: &Value,
    data_offset: usize,
    logical_path: &str,
) -> Result<Option<Vec<u8>>, String> {
    let mut cur = header;
    for seg in logical_path.split('/') {
        let Some(next) = cur.get("files").and_then(|f| f.get(seg)) else {
            return Ok(None);
        };
        cur = next;
    }
    if cur.get("unpacked").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Ok(None);
    }
    let Some(offset_str) = cur.get("offset").and_then(|v| v.as_str()) else {
        return Ok(None);
    };
    let Ok(offset) = offset_str.parse::<usize>() else {
        return Ok(None);
    };
    let Some(size) = cur.get("size").and_then(|v| v.as_u64()) else {
        return Ok(None);
    };
    let seek_pos = (data_offset + offset) as u64;
    file.seek(SeekFrom::Start(seek_pos))
        .map_err(|e| format!("Error buscando offset en ASAR: {}", e))?;
    let mut buf = vec![0u8; size as usize];
    file.read_exact(&mut buf)
        .map_err(|e| format!("Error leyendo entrada '{}' de ASAR: {}", logical_path, e))?;
    Ok(Some(buf))
}

fn collect_paths(node: &Value, prefix: &str, out: &mut Vec<String>) {
    if let Some(files) = node.get("files").and_then(|v| v.as_object()) {
        for (name, child) in files {
            let next = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{}/{}", prefix, name)
            };
            collect_paths(child, &next, out);
        }
    } else if node.get("link").is_none()
        && !node
            .get("unpacked")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        && node.get("offset").is_some()
    {
        out.push(prefix.to_string());
    }
}

fn compute_integrity(data: &[u8]) -> Value {
    let full_hash = hex::encode(Sha256::digest(data));
    let mut blocks = Vec::new();
    if data.is_empty() {
        blocks.push(Value::String(full_hash.clone()));
    } else {
        let mut off = 0;
        while off < data.len() {
            let end = (off + BLOCK_SIZE).min(data.len());
            blocks.push(Value::String(hex::encode(Sha256::digest(&data[off..end]))));
            off = end;
        }
    }
    let mut obj = Map::new();
    obj.insert("algorithm".into(), Value::String("SHA256".into()));
    obj.insert("hash".into(), Value::String(full_hash));
    obj.insert("blockSize".into(), Value::Number((BLOCK_SIZE as u64).into()));
    obj.insert("blocks".into(), Value::Array(blocks));
    Value::Object(obj)
}

#[allow(clippy::too_many_arguments)]
fn clone_and_patch_node<'a>(
    node: &Value,
    prefix: &str,
    src_raw: &'a [u8],
    src_data_offset: usize,
    replacements: &'a HashMap<String, Vec<u8>>,
    chunks: &mut Vec<&'a [u8]>,
    current_offset: &mut usize,
    stats: &mut RepackStats,
) -> Result<Value, String> {
    if let Some(files) = node.get("files").and_then(|v| v.as_object()) {
        let mut new_files = Map::with_capacity(files.len());
        for (name, child) in files {
            let next = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{}/{}", prefix, name)
            };
            let cloned = clone_and_patch_node(
                child,
                &next,
                src_raw,
                src_data_offset,
                replacements,
                chunks,
                current_offset,
                stats,
            )?;
            new_files.insert(name.clone(), cloned);
        }
        let mut dir_obj = Map::new();
        dir_obj.insert("files".into(), Value::Object(new_files));
        if node.get("unpacked").and_then(|v| v.as_bool()).unwrap_or(false) {
            dir_obj.insert("unpacked".into(), Value::Bool(true));
        }
        return Ok(Value::Object(dir_obj));
    }

    // Symlink
    if node.get("link").is_some() {
        return Ok(node.clone());
    }

    // Unpacked companion file (lives in app.asar.unpacked)
    if node.get("unpacked").and_then(|v| v.as_bool()).unwrap_or(false) {
        stats.unpacked_count += 1;
        return Ok(node.clone());
    }

    // Packed regular file
    let (file_slice, was_replaced): (&'a [u8], bool) = if let Some(rep) = replacements.get(prefix) {
        stats.replaced_count += 1;
        (rep.as_slice(), true)
    } else {
        let orig_offset: usize = node
            .get("offset")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("Falta offset en entrada '{}'", prefix))?
            .parse()
            .map_err(|_| format!("Offset inválido en entrada '{}'", prefix))?;
        let orig_size: usize = node
            .get("size")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("Falta size en entrada '{}'", prefix))?
            as usize;
        let start = src_data_offset + orig_offset;
        let end = start + orig_size;
        let slice = src_raw
            .get(start..end)
            .ok_or_else(|| format!("Entrada '{}' fuera de rango en ASAR origen", prefix))?;
        stats.preserved_count += 1;
        (slice, false)
    };

    let mut entry = Map::new();
    entry.insert("size".into(), Value::Number((file_slice.len() as u64).into()));
    entry.insert("offset".into(), Value::String(current_offset.to_string()));
    if node
        .get("executable")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        entry.insert("executable".into(), Value::Bool(true));
    }
    if let Some(orig_integrity) = node.get("integrity") {
        if was_replaced {
            entry.insert("integrity".into(), compute_integrity(file_slice));
        } else {
            entry.insert("integrity".into(), orig_integrity.clone());
        }
    }

    chunks.push(file_slice);
    *current_offset += file_slice.len();
    Ok(Value::Object(entry))
}

fn verify_repacked_asar(
    asar_path: &Path,
    replacements: &HashMap<String, Vec<u8>>,
) -> Result<(), String> {
    let check = AsarArchive::open(asar_path)?;
    for (k, expected) in replacements {
        let actual = check
            .read_file(k)
            .ok_or_else(|| format!("Verificación falló: '{}' no se encontró en el ASAR generado", k))?;
        if actual != expected.as_slice() {
            return Err(format!(
                "Verificación falló: bytes de '{}' no coinciden tras reempaquetar",
                k
            ));
        }
    }
    Ok(())
}
