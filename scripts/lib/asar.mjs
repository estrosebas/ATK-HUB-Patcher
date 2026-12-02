import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";

const BLOCK_SIZE = 4 * 1024 * 1024; // 4 MiB Electron standard ASAR integrity block size

/**
 * Read Chromium Pickle uint32 header from an ASAR file.
 * Format:
 *  [0..4]   uint32LE: 4 (pickle payload size of outer header = 4)
 *  [4..8]   uint32LE: headerPickleSize (aligned to 4)
 *  [8..12]  uint32LE: headerJsonPicklePayloadSize (= 4 + alignedJsonByteLen)
 *  [12..16] uint32LE: headerJsonByteLen
 *  [16..16+headerJsonByteLen] UTF-8 JSON
 *  payload starts at: 8 + headerPickleSize
 */
export function readAsar(asarPath) {
  const buf = fs.readFileSync(asarPath);
  const outerPayloadSize = buf.readUInt32LE(0);
  if (outerPayloadSize !== 4) {
    throw new Error(`Unexpected ASAR outer pickle size: ${outerPayloadSize}`);
  }
  const headerPickleSize = buf.readUInt32LE(4);
  const jsonByteLen = buf.readUInt32LE(12);
  const headerJsonStr = buf.subarray(16, 16 + jsonByteLen).toString("utf8");
  const header = JSON.parse(headerJsonStr);
  const dataOffset = 8 + headerPickleSize;
  return { buf, header, dataOffset };
}

function computeIntegrity(dataBuf) {
  const fullHash = crypto.createHash("sha256").update(dataBuf).digest("hex");
  const blocks = [];
  if (dataBuf.length === 0) {
    blocks.push(fullHash);
  } else {
    for (let off = 0; off < dataBuf.length; off += BLOCK_SIZE) {
      const slice = dataBuf.subarray(off, Math.min(off + BLOCK_SIZE, dataBuf.length));
      blocks.push(crypto.createHash("sha256").update(slice).digest("hex"));
    }
  }
  return {
    algorithm: "SHA256",
    hash: fullHash,
    blockSize: BLOCK_SIZE,
    blocks,
  };
}

/**
 * Surgically repack an existing ASAR archive, replacing only the entries in `replacements`
 * (Map<logicalPathWithForwardSlashes, Buffer>), preserving all other files, executable flags,
 * symlinks, and `unpacked: true` entries byte-for-byte.
 */
export function repackAsar(srcAsarPath, dstAsarPath, replacements) {
  const { buf: srcBuf, header: srcHeader, dataOffset: srcDataOffset } = readAsar(srcAsarPath);
  const chunks = [];
  let currentOffset = 0;
  let replacedCount = 0;
  let preservedCount = 0;
  let unpackedCount = 0;

  function cloneTree(node, prefix) {
    if (node.files) {
      const outFiles = {};
      for (const [name, child] of Object.entries(node.files)) {
        const childPath = prefix ? `${prefix}/${name}` : name;
        outFiles[name] = cloneTree(child, childPath);
      }
      const res = { files: outFiles };
      if (node.unpacked) res.unpacked = true;
      return res;
    }

    // Symlink
    if (node.link !== undefined) {
      return { ...node };
    }

    // Unpacked file (lives in app.asar.unpacked — never stored in ASAR payload)
    if (node.unpacked) {
      unpackedCount++;
      return { ...node };
    }

    // Packed regular file
    let fileBuf;
    if (replacements.has(prefix)) {
      fileBuf = replacements.get(prefix);
      replacedCount++;
    } else {
      const origOffset = Number(node.offset);
      const origSize = Number(node.size);
      fileBuf = srcBuf.subarray(srcDataOffset + origOffset, srcDataOffset + origOffset + origSize);
      preservedCount++;
    }

    const entry = {
      size: fileBuf.length,
      offset: String(currentOffset),
    };
    if (node.executable) entry.executable = true;
    if (node.integrity) {
      entry.integrity = replacements.has(prefix) ? computeIntegrity(fileBuf) : node.integrity;
    }

    chunks.push(fileBuf);
    currentOffset += fileBuf.length;
    return entry;
  }

  const newHeader = cloneTree(srcHeader, "");

  // Check if any replacement path was not found in the archive
  for (const key of replacements.keys()) {
    // Verify it exists by walking newHeader
    const parts = key.split("/");
    let cur = newHeader;
    for (const p of parts) {
      cur = cur?.files?.[p];
    }
    if (!cur) {
      throw new Error(`Replacement path not found in source ASAR: ${key}`);
    }
  }

  const headerJsonBuf = Buffer.from(JSON.stringify(newHeader), "utf8");
  const alignedJsonLen = (headerJsonBuf.length + 3) & ~3;
  const headerPicklePayloadSize = 4 + alignedJsonLen; // uint32(jsonLen) + padded json
  const headerPickleSize = 4 + headerPicklePayloadSize; // uint32(payloadSize) + payload

  const headerPrefix = Buffer.alloc(16 + alignedJsonLen, 0);
  headerPrefix.writeUInt32LE(4, 0);
  headerPrefix.writeUInt32LE(headerPickleSize, 4);
  headerPrefix.writeUInt32LE(headerPicklePayloadSize, 8);
  headerPrefix.writeUInt32LE(headerJsonBuf.length, 12);
  headerJsonBuf.copy(headerPrefix, 16);

  fs.mkdirSync(path.dirname(dstAsarPath), { recursive: true });
  const fd = fs.openSync(dstAsarPath, "w");
  try {
    fs.writeSync(fd, headerPrefix);
    for (const chunk of chunks) {
      if (chunk.length > 0) fs.writeSync(fd, chunk);
    }
  } finally {
    fs.closeSync(fd);
  }

  return {
    replacedCount,
    preservedCount,
    unpackedCount,
    totalBytes: headerPrefix.length + currentOffset,
  };
}
