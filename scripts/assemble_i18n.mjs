import fs from "node:fs";
import path from "node:path";

const ROOT = path.resolve(import.meta.dir, "..");
const CJK_RE = /[\u4e00-\u9fff\u3040-\u30ff]/;
const PLACEHOLDER_RE = /\{[^{}]+\}/g;

const zh = JSON.parse(fs.readFileSync(path.join(ROOT, "i18n/source/zh-CN.json"), "utf8"));
const en = JSON.parse(fs.readFileSync(path.join(ROOT, "i18n/source/en-us.json"), "utf8"));
const manifest = JSON.parse(fs.readFileSync(path.join(ROOT, "i18n/manifest.json"), "utf8"));

const translated = {};
let missingChunks = [];
for (let i = 0; i < 8; i++) {
  const p = path.join(ROOT, `i18n/translated/chunk_${i}.json`);
  if (!fs.existsSync(p)) {
    missingChunks.push(p);
    continue;
  }
  const obj = JSON.parse(fs.readFileSync(p, "utf8"));
  for (const [k, v] of Object.entries(obj)) {
    translated[String(k)] = v;
  }
}

if (missingChunks.length > 0) {
  console.error("Missing translated chunks:", missingChunks);
  process.exit(1);
}

// Verify coverage & CJK & placeholders
let missingIds = [];
let cjkLeft = [];
let placeholderMismatch = [];

for (let i = 0; i < 8; i++) {
  const srcChunk = JSON.parse(fs.readFileSync(path.join(ROOT, `i18n/chunks/chunk_${i}.json`), "utf8"));
  for (const item of srcChunk) {
    const idStr = String(item.id);
    if (!(idStr in translated) || typeof translated[idStr] !== "string") {
      missingIds.push(item.id);
      continue;
    }
    const esVal = translated[idStr];
    if (CJK_RE.test(esVal)) {
      cjkLeft.push({ id: item.id, es: esVal, zh: item.zh });
    }
    const refText = item.en || item.zh;
    const refPh = (refText.match(PLACEHOLDER_RE) || []).sort().join(",");
    const esPh = (esVal.match(PLACEHOLDER_RE) || []).sort().join(",");
    if (refPh !== esPh) {
      placeholderMismatch.push({ id: item.id, refPh, esPh, refText, esVal });
    }
  }
}

console.log(`Loaded translations: ${Object.keys(translated).length} / ${manifest.unique_to_translate}`);
console.log(`Missing IDs: ${missingIds.length}`);
console.log(`CJK leftover: ${cjkLeft.length}`);
console.log(`Placeholder mismatches: ${placeholderMismatch.length}`);
if (cjkLeft.length > 0) console.log("Sample CJK leftover:", cjkLeft.slice(0, 10));
if (placeholderMismatch.length > 0) console.log("Sample placeholder mismatch:", placeholderMismatch.slice(0, 10));

// Reconstruct nested es-ES.json matching exact structure of zh-CN.json
function rebuild(node, prefix = "") {
  if (typeof node === "string") {
    if (prefix in manifest.passthrough_map) {
      return manifest.passthrough_map[prefix];
    }
    const id = manifest.key_to_id[prefix];
    if (id !== undefined && String(id) in translated) {
      return translated[String(id)];
    }
    return node;
  }
  if (Array.isArray(node)) {
    return node.map((v, idx) => rebuild(v, `${prefix}.${idx}`));
  }
  if (node && typeof node === "object") {
    const out = {};
    for (const [k, v] of Object.entries(node)) {
      const nk = prefix ? `${prefix}.${k}` : k;
      out[k] = rebuild(v, nk);
    }
    return out;
  }
  return node;
}

const esObj = rebuild(zh);
fs.writeFileSync(path.join(ROOT, "i18n/es-ES.json"), JSON.stringify(esObj, null, 2), "utf8");
console.log("Wrote i18n/es-ES.json");

if (missingIds.length > 0 || cjkLeft.length > 0) {
  process.exit(2);
}
