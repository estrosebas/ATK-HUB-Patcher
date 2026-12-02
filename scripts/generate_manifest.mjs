import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";

// Usage:
//   bun scripts/generate_manifest.mjs --exe <path> --version <1.1.0> --repo <owner/repo> --out-dir <dir> [--notes "..."] [--target-atk "3.2.34"]

const args = process.argv.slice(2);
function getArg(name, fallback = "") {
  const idx = args.indexOf(name);
  return idx !== -1 && idx + 1 < args.length ? args[idx + 1] : fallback;
}

const exePath = getArg("--exe");
const version = getArg("--version").replace(/^v/i, "");
const repo = getArg("--repo", "estrosebas/ATK-HUB-Patcher");
const outDir = getArg("--out-dir", path.dirname(exePath || "."));
const notes = getArg("--notes", "");
const targetAtk = getArg("--target-atk", "3.2.34");
const customUrl = getArg("--download-url", "");

if (!exePath || !version) {
  console.error("Usage: bun scripts/generate_manifest.mjs --exe <path> --version <X.Y.Z> [--repo owner/repo] [--out-dir dir]");
  process.exit(1);
}

const buf = fs.readFileSync(exePath);
const sha256 = crypto.createHash("sha256").update(buf).digest("hex");
const exeName = path.basename(exePath);
const tag = `v${version}`;
const downloadUrl =
  customUrl || `https://github.com/${repo}/releases/download/${tag}/${exeName}`;

const manifest = {
  version,
  tag,
  published_at: new Date().toISOString(),
  target_atk_version: targetAtk,
  exe_name: exeName,
  download_url: downloadUrl,
  sha256,
  size_bytes: buf.length,
  notes: notes.trim() || `ATK HUB Patcher ${tag} (soporte ATK HUB v${targetAtk}).`,
};

fs.mkdirSync(outDir, { recursive: true });
const manifestPath = path.join(outDir, "manifest.json");
const sumsPath = path.join(outDir, "SHA256SUMS.txt");

fs.writeFileSync(manifestPath, JSON.stringify(manifest, null, 2) + "\n", "utf8");
fs.writeFileSync(sumsPath, `${sha256}  ${exeName}\n`, "utf8");

console.log(`Generated ${manifestPath}`);
console.log(`  version: ${version}`);
console.log(`  size:    ${(buf.length / (1024 * 1024)).toFixed(2)} MB`);
console.log(`  sha256:  ${sha256}`);
console.log(`  url:     ${downloadUrl}`);
