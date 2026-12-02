import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

const ROOT = path.resolve(import.meta.dir, "..");
const esLocale = JSON.parse(fs.readFileSync(path.join(ROOT, "i18n/es-ES.json"), "utf8"));
const hcManifest = JSON.parse(fs.readFileSync(path.join(ROOT, "i18n/hardcoded_manifest.json"), "utf8"));

const hcTranslated = {};
for (let i = 0; i < 5; i++) {
  Object.assign(
    hcTranslated,
    JSON.parse(fs.readFileSync(path.join(ROOT, `i18n/translated/hardcoded_${i}.json`), "utf8"))
  );
}

// Build zh -> es dictionary (keyed by exact raw inner string from JS/JSON literal)
const hardcodedMap = {};
for (const entry of hcManifest) {
  const es = hcTranslated[String(entry.id)];
  if (typeof es !== "string") {
    throw new Error(`Missing translation for hardcoded ID ${entry.id}`);
  }
  hardcodedMap[entry.zh] = es;
}

// Read current patcher version directly from patcher/Cargo.toml
const cargoToml = fs.readFileSync(path.join(ROOT, "patcher/Cargo.toml"), "utf8");
const verMatch = cargoToml.match(/^version\s*=\s*"([^"]+)"/m);
const patcherVersion = verMatch ? verMatch[1] : "1.1.0";

const payload = {
  version: patcherVersion,
  targetAppVersion: "3.2.34",
  esLocale,
  hardcodedMap,
};

const rawJson = Buffer.from(JSON.stringify(payload), "utf8");
const gz = zlib.gzipSync(rawJson, { level: 9 });

const outDir = path.join(ROOT, "patcher/assets");
fs.mkdirSync(outDir, { recursive: true });
const outPath = path.join(outDir, "payload.json.gz");
fs.writeFileSync(outPath, gz);

console.log(`Exported ${outPath} (v${patcherVersion})`);
console.log(`  Raw JSON: ${(rawJson.length / 1024).toFixed(1)} KB`);
console.log(`  Gzip lvl9: ${(gz.length / 1024).toFixed(1)} KB`);
console.log(`  Hardcoded entries: ${Object.keys(hardcodedMap).length}`);
