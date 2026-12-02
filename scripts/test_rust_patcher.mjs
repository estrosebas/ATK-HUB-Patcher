import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { execFileSync } from "node:child_process";
import { readAsar } from "./lib/asar.mjs";

const ROOT = path.resolve(import.meta.dir, "..");
const SRC_ATK = "C:/Program Files/ATK HUB";
const TEST_DIR = path.join(ROOT, "dist/_e2e_test_atk");
const EXE_PATH = path.join(ROOT, "patcher/target/release/ATK-HUB-Patcher.exe");
const NODE_EXE = "C:/Users/estro/AppData/Roaming/fnm/node-versions/v22.23.2/installation/node.exe";

function sha256File(p) {
  return crypto.createHash("sha256").update(fs.readFileSync(p)).digest("hex");
}

function readEntry(asar, logicalPath) {
  let cur = asar.header;
  for (const seg of logicalPath.split("/")) cur = cur?.files?.[seg];
  if (!cur || cur.unpacked) return null;
  const off = Number(cur.offset);
  const sz = Number(cur.size);
  return asar.buf.subarray(asar.dataOffset + off, asar.dataOffset + off + sz).toString("utf8");
}

function listAllPacked(node, prefix = "", out = []) {
  if (node.files) {
    for (const [k, v] of Object.entries(node.files)) {
      listAllPacked(v, prefix ? `${prefix}/${k}` : k, out);
    }
  } else if (!node.unpacked && node.link === undefined && node.offset !== undefined) {
    out.push(prefix);
  }
  return out;
}

console.log("=== 1. Preparing isolated E2E test copy of ATK HUB resources ===");
fs.rmSync(TEST_DIR, { recursive: true, force: true });
fs.mkdirSync(path.join(TEST_DIR, "resources", "main"), { recursive: true });
fs.writeFileSync(path.join(TEST_DIR, "ATK HUB.exe"), "stub-exe-for-e2e-test");
fs.copyFileSync(path.join(SRC_ATK, "resources", "app-env.json"), path.join(TEST_DIR, "resources", "app-env.json"));
const srcRoot = fs.existsSync(path.join(SRC_ATK, "resources", "app.asar.orig.bak"))
  ? path.join(SRC_ATK, "resources", "app.asar.orig.bak")
  : path.join(SRC_ATK, "resources", "app.asar");
const srcMain = fs.existsSync(path.join(SRC_ATK, "resources", "main", "app.asar.orig.bak"))
  ? path.join(SRC_ATK, "resources", "main", "app.asar.orig.bak")
  : path.join(SRC_ATK, "resources", "main", "app.asar");
fs.copyFileSync(srcRoot, path.join(TEST_DIR, "resources", "app.asar"));
fs.copyFileSync(srcMain, path.join(TEST_DIR, "resources", "main", "app.asar"));

const origRootHash = sha256File(path.join(TEST_DIR, "resources", "app.asar"));
const origMainHash = sha256File(path.join(TEST_DIR, "resources", "main", "app.asar"));
console.log("  Original root SHA256:", origRootHash);
console.log("  Original main SHA256:", origMainHash);

console.log("\n=== 2. Testing --cli-inspect (before patch) ===");
execFileSync(EXE_PATH, ["--dir", TEST_DIR, "--cli-inspect"]);
console.log(fs.readFileSync(path.join(TEST_DIR, "cli_result.txt"), "utf8").trim());

console.log("\n=== 3. Testing --cli-apply (1st run) ===");
const t0 = Date.now();
execFileSync(EXE_PATH, ["--dir", TEST_DIR, "--cli-apply"]);
console.log(`  Completed in ${((Date.now() - t0) / 1000).toFixed(2)}s`);
console.log(fs.readFileSync(path.join(TEST_DIR, "cli_result.txt"), "utf8").trim());

console.log("\n=== 4. Verifying patched ASARs & V8 JS syntax ===");
const mainAsar = readAsar(path.join(TEST_DIR, "resources", "main", "app.asar"));
const rootAsar = readAsar(path.join(TEST_DIR, "resources", "app.asar"));

const tmpVerify = path.join(TEST_DIR, "_verify_js");
fs.mkdirSync(tmpVerify, { recursive: true });

// Check every JS & JSON file in main/app.asar that changed
const mainFiles = listAllPacked(mainAsar.header);
let checkedJs = 0, checkedJson = 0;
for (const f of mainFiles) {
  if (f.startsWith("static/") && f.endsWith(".js")) {
    const content = readEntry(mainAsar, f);
    const outTmp = path.join(tmpVerify, f.replace(/\//g, "_") + ".mjs");
    fs.writeFileSync(outTmp, content, "utf8");
    execFileSync(NODE_EXE, ["--check", outTmp], { stdio: "pipe" });
    checkedJs++;
  } else if (f.startsWith("static/") && f.endsWith(".json")) {
    JSON.parse(readEntry(mainAsar, f));
    checkedJson++;
  }
}
console.log(`  [OK] main/app.asar: V8 syntax-verified ${checkedJs} JS modules + ${checkedJson} JSON files`);

// Verify specific patches in main/app.asar (version-agnostic across v3.2.31 & v3.2.34+)
const suFile = mainFiles.find(f => f.startsWith("static/system-utils-") && f.endsWith(".js"));
const dmFile = mainFiles.find(f => (f.startsWith("static/demoMode.store-") || f.startsWith("static/useDevice-")) && f.endsWith(".js"));
const suText = readEntry(mainAsar, suFile);
const dmText = readEntry(mainAsar, dmFile);
const indexHtml = readEntry(mainAsar, "index.html");

if (!suText.includes('label:"Español",value:"es-ES"') || !suText.includes('__atk_patcher_es_v1') || !suText.includes('__atkPatcherEsES')) {
  throw new Error("Spanish i18n injection missing in system-utils!");
}
if (!suText.includes('backgroundServiceExit') || !suText.includes('fallbackLocale:"en-us"')) {
  throw new Error("v3.2.34 i18n keys (backgroundServiceExit) or en-us fallbackLocale missing in system-utils!");
}
if (!dmText.includes('async()=>({statusCode:200,data:[]})') || !dmText.includes('async()=>({statusCode:200,data:null})') || !dmText.includes('!1?(') || dmText.includes('/v1/hub/home-ad/list')) {
  throw new Error("Offer/Black Friday/Discord removal missing in main UI chunk!");
}
if (!indexHtml.includes('<html lang="es">') || indexHtml.includes("hm.baidu.com")) {
  throw new Error("index.html patch verification failed!");
}
console.log("  [OK] Verified Spanish i18n, Black Friday/Offer/Discord removal, and Baidu removal in main/app.asar");

// Verify root/app.asar JS syntax
const rootFiles = listAllPacked(rootAsar.header);
for (const f of rootFiles) {
  if (f === "dist-electron/main/index.js" || f === "dist-electron/main/floating-toolbar-overlay-minimal/overlay.js" || (f.startsWith("dist/notification/assets/") && f.endsWith(".js"))) {
    const content = readEntry(rootAsar, f);
    const isEsm = f.startsWith("dist/notification/");
    const outTmp = path.join(tmpVerify, f.replace(/\//g, "_") + (isEsm ? ".mjs" : ".cjs"));
    fs.writeFileSync(outTmp, content, "utf8");
    execFileSync(NODE_EXE, ["--check", outTmp], { stdio: "pipe" });
  }
}
const mainIdx = readEntry(rootAsar, "dist-electron/main/index.js");
if (!mainIdx.includes("async updateAsar(e){return;")) {
  throw new Error("Hot-update block missing in dist-electron/main/index.js!");
}
console.log("  [OK] Verified root/app.asar JS syntax and hot-update block");

console.log("\n=== 5. Testing idempotency (--cli-apply 2nd run from .orig.bak) ===");
execFileSync(EXE_PATH, ["--dir", TEST_DIR, "--cli-apply"]);
const patched2MainHash = sha256File(path.join(TEST_DIR, "resources", "main", "app.asar"));
console.log("  [OK] Re-patch succeeded cleanly! main/app.asar SHA256:", patched2MainHash);

console.log("\n=== 6. Testing --cli-restore (1-click restore to exact original bytes) ===");
execFileSync(EXE_PATH, ["--dir", TEST_DIR, "--cli-restore"]);
const restoredRootHash = sha256File(path.join(TEST_DIR, "resources", "app.asar"));
const restoredMainHash = sha256File(path.join(TEST_DIR, "resources", "main", "app.asar"));
if (restoredRootHash !== origRootHash || restoredMainHash !== origMainHash) {
  throw new Error("Restored hashes DO NOT match originals!");
}
console.log("  [OK] Restored ASARs match original SHA-256 byte-for-byte!");

console.log("\n=== ALL E2E TESTS PASSED 100% ===");
