import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";

// Usage: bun scripts/bump_release.mjs 1.2.0 "Notas opcionales"
const ROOT = path.resolve(import.meta.dir, "..");
const rawVer = (process.argv[2] || "").trim().replace(/^v/i, "");
const notes = (process.argv[3] || "").trim();

if (!/^\d+\.\d+\.\d+$/.test(rawVer)) {
  console.error("Uso: bun scripts/bump_release.mjs <MAJOR.MINOR.PATCH> [notas]");
  console.error('Ejemplo: bun scripts/bump_release.mjs 1.2.0 "Soporte ATK HUB v3.2.35"');
  process.exit(1);
}

const cargoPath = path.join(ROOT, "patcher/Cargo.toml");
const cargo = fs.readFileSync(cargoPath, "utf8");
const updatedCargo = cargo.replace(/^version\s*=\s*"[^"]+"/m, `version = "${rawVer}"`);
if (cargo === updatedCargo && !cargo.includes(`version = "${rawVer}"`)) {
  throw new Error("No se encontró el campo `version = ...` en patcher/Cargo.toml");
}
fs.writeFileSync(cargoPath, updatedCargo, "utf8");
console.log(`[OK] patcher/Cargo.toml -> version = "${rawVer}"`);

// Regenerate compressed payload with matching version
execFileSync("bun", [path.join(ROOT, "scripts/export_patcher_payload.mjs")], { stdio: "inherit" });

const tag = `v${rawVer}`;
console.log("\nSiguientes pasos para publicar automáticamente vía GitHub Actions:");
console.log(`  git add patcher/Cargo.toml patcher/assets/payload.json.gz i18n/`);
console.log(`  git commit -m "release: ${tag}${notes ? ` - ${notes}` : ""}"`);
console.log(`  git tag -a ${tag} -m "${notes || `Release ${tag}`}"`);
console.log(`  git push origin main --tags`);
