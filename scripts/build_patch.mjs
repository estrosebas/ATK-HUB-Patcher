import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { repackAsar } from "./lib/asar.mjs";

const ROOT = path.resolve(import.meta.dir, "..");
const ROOT_SRC_ASAR = "C:/Program Files/ATK HUB/resources/app.asar";
const MAIN_SRC_ASAR = "C:/Program Files/ATK HUB/resources/main/app.asar";

const EXTRACTED_MAIN = path.join(ROOT, "extracted/main-asar");
const EXTRACTED_ROOT = path.join(ROOT, "extracted/root-asar");

const DIST_ROOT_ASAR = path.join(ROOT, "dist/app.asar");
const DIST_MAIN_ASAR = path.join(ROOT, "dist/main/app.asar");

const NODE_EXE = "C:/Users/estro/AppData/Roaming/fnm/node-versions/v22.23.2/installation/node.exe";

function escapeForQuote(str, quote) {
  // Replace raw newlines/CR/LS/PS if any snuck in
  let s = str
    .replace(/\r/g, "\\r")
    .replace(/\n/g, "\\n")
    .replace(/\u2028/g, "\\u2028")
    .replace(/\u2029/g, "\\u2029");

  if (quote === '"') {
    // Escape unescaped double quotes
    s = s.replace(/(?<!\\)((?:\\\\)*)"/g, '$1\\"');
  } else if (quote === "'") {
    // Escape unescaped single quotes
    s = s.replace(/(?<!\\)((?:\\\\)*)'/g, "$1\\'");
  } else {
    // Template literal chunk (` or }`)
    s = s.replace(/(?<!\\)((?:\\\\)*)`/g, "$1\\`");
    s = s.replace(/(?<!\\)((?:\\\\)*)\$\{/g, "$1\\${");
  }
  return s;
}

function mustReplace(src, target, replacement, label) {
  if (!src.includes(target)) {
    throw new Error(`Pattern not found for patch [${label}]: ${target.slice(0, 120)}`);
  }
  return src.replace(target, replacement);
}

function verifyJsSyntax(label, content, isModule = true) {
  const tmpFile = path.join(ROOT, "dist/_verify", label.replace(/[^a-zA-Z0-9._-]/g, "_") + (isModule ? ".mjs" : ".cjs"));
  fs.mkdirSync(path.dirname(tmpFile), { recursive: true });
  fs.writeFileSync(tmpFile, content, "utf8");
  try {
    execFileSync(NODE_EXE, ["--check", tmpFile], { stdio: "pipe" });
  } catch (err) {
    throw new Error(`JS syntax check FAILED for ${label}:\n${err.stderr?.toString() || err.message}`);
  }
}

// 1. Load assembled es-ES.json
const esLocalePath = path.join(ROOT, "i18n/es-ES.json");
if (!fs.existsSync(esLocalePath)) {
  throw new Error("Missing i18n/es-ES.json. Run scripts/assemble_i18n.mjs first.");
}
const esLocale = JSON.parse(fs.readFileSync(esLocalePath, "utf8"));

// 2. Load hardcoded CJK manifest & translated chunks
const hcManifest = JSON.parse(fs.readFileSync(path.join(ROOT, "i18n/hardcoded_manifest.json"), "utf8"));
const hcTranslated = {};
for (let i = 0; i < 5; i++) {
  const p = path.join(ROOT, `i18n/translated/hardcoded_${i}.json`);
  if (!fs.existsSync(p)) {
    throw new Error(`Missing translated hardcoded chunk: ${p}`);
  }
  Object.assign(hcTranslated, JSON.parse(fs.readFileSync(p, "utf8")));
}

const CJK_RE = /[\u4e00-\u9fff\u3040-\u30ff]/;
let hcMissing = 0, hcCjk = 0;
for (const entry of hcManifest) {
  const val = hcTranslated[String(entry.id)];
  if (typeof val !== "string") hcMissing++;
  else if (CJK_RE.test(val)) hcCjk++;
}
console.log(`Hardcoded strings loaded: ${Object.keys(hcTranslated).length}/${hcManifest.length} | missing: ${hcMissing} | leftover CJK: ${hcCjk}`);
if (hcMissing > 0) throw new Error(`Missing ${hcMissing} hardcoded translations!`);

// Group occurrences by file
const fileEdits = new Map(); // "group::rel" -> [{innerStart, innerEnd, quote, esText}]
for (const entry of hcManifest) {
  const esText = hcTranslated[String(entry.id)];
  for (const occ of entry.samples) {
    const key = `${occ.group}::${occ.rel}`;
    if (!fileEdits.has(key)) fileEdits.set(key, []);
    fileEdits.get(key).push({
      innerStart: occ.innerStart,
      innerEnd: occ.innerEnd,
      quote: occ.quote,
      esText,
    });
  }
}

const mainReplacements = new Map(); // logicalPath -> Buffer
const rootReplacements = new Map(); // logicalPath -> Buffer

// Helper: apply descending byte-offset edits to a file
function applyOffsetEdits(group, rel) {
  const base = group === "main-asar" ? EXTRACTED_MAIN : EXTRACTED_ROOT;
  let content = fs.readFileSync(path.join(base, rel), "utf8");
  const edits = fileEdits.get(`${group}::${rel}`) || [];
  // Sort descending by innerStart so earlier offsets never shift
  edits.sort((a, b) => b.innerStart - a.innerStart);

  let prevStart = Infinity;
  for (const ed of edits) {
    if (ed.innerEnd > prevStart) {
      console.warn(`Skipping overlapping edit in ${rel} @${ed.innerStart}..${ed.innerEnd}`);
      continue;
    }
    const escaped = escapeForQuote(ed.esText, ed.quote);
    content = content.slice(0, ed.innerStart) + escaped + content.slice(ed.innerEnd);
    prevStart = ed.innerStart;
  }
  return content;
}

// 3. Apply hardcoded translations across all affected files in main-asar and root-asar
const patchedFiles = new Map(); // "group::rel" -> string
for (const key of fileEdits.keys()) {
  const [group, rel] = key.split("::");
  const patched = applyOffsetEdits(group, rel);
  patchedFiles.set(key, patched);
}

// 4. Patch system-utils-CJdBJRL5.js (add es-ES locale, selector, default & fallback)
{
  let su = fs.readFileSync(path.join(EXTRACTED_MAIN, "static/system-utils-CJdBJRL5.js"), "utf8");
  const esJsonLiteral = JSON.stringify(esLocale);

  su = mustReplace(
    su,
    'var Nve={"zh-CN":"zh-CN",',
    `var esES=${esJsonLiteral};var Nve={"es-ES":"es-ES",es:"es-ES","es-MX":"es-ES","es-AR":"es-ES","es-CO":"es-ES","es-CL":"es-ES","es-PE":"es-ES","es-VE":"es-ES","es-UY":"es-ES","es-EC":"es-ES","es-419":"es-ES","zh-CN":"zh-CN",`,
    "system-utils Nve + esES"
  );
  su = mustReplace(su, ',Ove="zh-CN";', ',Ove="es-ES";', "system-utils Ove default");
  su = mustReplace(su, 'var Ywe=[{label:"简体中文",value:"zh-CN"}', 'var Ywe=[{label:"Español",value:"es-ES"},{label:"简体中文",value:"zh-CN"}', "system-utils Ywe dropdown");
  su = mustReplace(su, 'var _we=Object.assign({"../../packages/atk-i18n/locales/RU.json":v,', 'var _we=Object.assign({"../../packages/atk-i18n/locales/es-ES.json":esES,"../../packages/atk-i18n/locales/RU.json":v,', "system-utils _we modules");
  su = mustReplace(su, 'fallbackLocale??"zh-CN"', 'fallbackLocale??"es-ES"', "system-utils fallbackLocale 1");
  su = mustReplace(su, 'fallbackLocale:"zh-CN"', 'fallbackLocale:"es-ES"', "system-utils fallbackLocale 2");
  su = mustReplace(su, 'var Qwe="zh-CN";', 'var Qwe="es-ES";', "system-utils Qwe default");

  // One-time migration on first launch so existing installs switch to es-ES immediately (still user-changeable in Settings)
  su = mustReplace(
    su,
    'const r="undefined"==typeof localStorage?"":localStorage.getItem(t)||"";if(r)return r;',
    'if("undefined"!=typeof localStorage&&!localStorage.getItem("__atk_patcher_es_v1")){localStorage.setItem("__atk_patcher_es_v1","1");localStorage.setItem(t,"es-ES");return"es-ES"}const r="undefined"==typeof localStorage?"":localStorage.getItem(t)||"";if(r)return r;',
    "system-utils one-time es-ES init"
  );

  verifyJsSyntax("static/system-utils-CJdBJRL5.js", su, true);
  mainReplacements.set("static/system-utils-CJdBJRL5.js", Buffer.from(su, "utf8"));
  console.log("[OK] Patched & verified static/system-utils-CJdBJRL5.js");
}

// 5. Patch demoMode.store-BX86g6j2.js (remove Black Friday / home-ad / exploration promos + locale date format)
{
  const key = "main-asar::static/demoMode.store-BX86g6j2.js";
  let dm = patchedFiles.get(key) || fs.readFileSync(path.join(EXTRACTED_MAIN, "static/demoMode.store-BX86g6j2.js"), "utf8");

  // Disable exploration-center external promo card API
  dm = mustReplace(
    dm,
    'EKt=async e=>yd.get(`${pa}/v1/exploration-center/external`,{headers:{"Accept-Language":e}}).then(e=>e.data).catch(e=>e.response.data)',
    'EKt=async()=>({statusCode:200,data:null})',
    "demoMode disable EKt exploration promo"
  );
  // Disable exploration click tracking
  dm = mustReplace(
    dm,
    'MKt=async e=>yd.post(`${pa}/v1/exploration-center/${e}/click`).then(e=>e.data).catch(e=>e.response.data)',
    'MKt=async()=>({statusCode:200,data:null})',
    "demoMode disable MKt exploration click"
  );
  // Disable Black Friday / Home Ad carousel API
  dm = mustReplace(
    dm,
    'LKt=async e=>yd.get(`${wt}/v1/hub/home-ad/list`,{headers:{"Accept-Language":e}}).then(e=>e.data).catch(e=>{var t;return null==e||null===(t=e.response)||void 0===t?void 0:t.data})',
    'LKt=async()=>({statusCode:200,data:[]})',
    "demoMode disable LKt home-ad carousel"
  );
  // Disable ExploreList page API
  dm = mustReplace(
    dm,
    '(async e=>yd.get(`${pa}/v1/exploration-center`,{headers:{"Accept-Language":e}}).then(e=>e.data).catch(e=>e.response.data))',
    '(async()=>({statusCode:200,data:[]}))',
    "demoMode disable ExploreList API"
  );
  // Force home ad & exploration dismissed guards to always true
  dm = mustReplace(
    dm,
    'function jzt(){return"always"===localStorage.getItem("exploration")}',
    'function jzt(){return!0}',
    "demoMode force jzt dismissed"
  );
  dm = mustReplace(
    dm,
    'function qzt(){return"1"===sessionStorage.getItem(Hzt)}',
    'function qzt(){return!0}',
    "demoMode force qzt dismissed"
  );
  // Remove purple Discord / survey banner in device settings sidebar
  dm = mustReplace(
    dm,
    '(null===(n=z(r).appConfig)||void 0===n?void 0:n.questionnaireConfig)?(we(),se("div",{key:0,class:"survey-entry"',
    '!1?(we(),se("div",{key:0,class:"survey-entry"',
    "demoMode remove sidebar Discord banner"
  );
  // Locale date formatting to es-ES
  dm = dm.replaceAll('.toLocaleDateString("zh-CN"', '.toLocaleDateString("es-ES"');
  dm = dm.replaceAll('.toLocaleString("zh-CN"', '.toLocaleString("es-ES"');
  // Map es-ES Accept-Language to en-us for ATK cloud APIs so remote data doesn't fall back to Chinese
  dm = dm.replaceAll('headers:{"Accept-Language":e}', 'headers:{"Accept-Language":"es-ES"===e?"en-us":e}');

  patchedFiles.set(key, dm);
  console.log("[OK] Removed promo banners / Black Friday offers in demoMode.store-BX86g6j2.js");
}

// 5b. Patch bootstrap-VstTYffQ.js default <html lang> fallback & Accept-Language
{
  const key = "main-asar::static/bootstrap-VstTYffQ.js";
  let bs = patchedFiles.get(key) || fs.readFileSync(path.join(EXTRACTED_MAIN, "static/bootstrap-VstTYffQ.js"), "utf8");
  bs = bs.replace('Gu.value)||"zh-CN"', 'Gu.value)||"es-ES"');
  bs = bs.replaceAll('headers:{"Accept-Language":e}', 'headers:{"Accept-Language":"es-ES"===e?"en-us":e}');
  patchedFiles.set(key, bs);
}

// 6. Patch main-asar/index.html (lang="es" + remove Baidu tracker)
{
  let html = fs.readFileSync(path.join(EXTRACTED_MAIN, "index.html"), "utf8");
  html = html.replace('<html lang="en">', '<html lang="es">');
  html = html.replace(
    /<script>\s*var _hmt = _hmt \|\| \[\];[\s\S]*?hm\.baidu\.com[\s\S]*?<\/script>/,
    "<script>var _hmt = _hmt || [];</script>"
  );
  mainReplacements.set("index.html", Buffer.from(html, "utf8"));
  console.log("[OK] Patched main-asar/index.html");
}

// 7. Patch root-asar/dist-electron/main/index.js (disable silent ASAR overwrite + default locale)
{
  const key = "root-asar::dist-electron/main/index.js";
  let mj = patchedFiles.get(key) || fs.readFileSync(path.join(EXTRACTED_ROOT, "dist-electron/main/index.js"), "utf8");
  mj = mustReplace(
    mj,
    "async updateAsar(e){if(!e||Lm!=parseInt(e.appVersion)||Fm>=e.asarVersion)return;",
    "async updateAsar(e){return;if(!e||Lm!=parseInt(e.appVersion)||Fm>=e.asarVersion)return;",
    "main/index.js prevent silent ASAR overwrite"
  );
  mj = mj.replaceAll('<html lang="zh-CN">', '<html lang="es">');
  mj = mj.replaceAll('locale:"zh-CN"', 'locale:"es-ES"');
  mj = mj.replaceAll("locale||'zh-CN'", "locale||'es-ES'");
  patchedFiles.set(key, mj);
  console.log("[OK] Disabled silent ASAR overwrite in dist-electron/main/index.js");
}

// 8. Patch root-asar HTML overlays
{
  const floatingHtml = `<!DOCTYPE html>
<html lang="es">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>Selección rápida · Ventana flotante</title>
    <link rel="stylesheet" href="./overlay.css" />
  </head>
  <body>
    <div class="hdr">
      <span>Selección rápida · Ventana flotante</span><span class="badge" id="cnt">0 car.</span>
    </div>
    <div class="body">
      <pre id="x"></pre>
      <div class="row">
        <button type="button" class="btn btn-p" id="copy">Copiar todo</button>
        <button type="button" class="btn btn-s" id="hub">Ajustes de barra flotante</button>
        <button type="button" class="btn btn-g" id="close">Cerrar</button>
      </div>
      <p class="hint">Ventana cargada localmente junto a la selección o posición del cursor.</p>
    </div>
    <script src="./overlay.js"></script>
  </body>
</html>
`;
  rootReplacements.set("dist-electron/main/floating-toolbar-overlay-minimal/index.html", Buffer.from(floatingHtml, "utf8"));

  let wpHtml = fs.readFileSync(path.join(EXTRACTED_ROOT, "dist/wallpaper/image/index.html"), "utf8");
  wpHtml = wpHtml
    .replace('<html lang="en">', '<html lang="es">')
    .replace("<title>Wallpaper Player</title>", "<title>Reproductor de fondo</title>")
    .replace("'视频加载失败: '", "'Error al cargar el video: '")
    .replace("'视频播放失败:'", "'Error al reproducir el video:'")
    .replace("'图片加载失败: '", "'Error al cargar la imagen: '")
    .replace("'未指定媒体源'", "'No se especificó ninguna fuente multimedia'");
  rootReplacements.set("dist/wallpaper/image/index.html", Buffer.from(wpHtml, "utf8"));
  console.log("[OK] Patched HTML overlays in root-asar");
}

// 9. Syntax-verify EVERY patched JS & JSON file and register into replacement maps
for (const [key, content] of patchedFiles.entries()) {
  const [group, rel] = key.split("::");
  if (rel.endsWith(".json")) {
    JSON.parse(content); // throws if invalid JSON
  } else if (rel.endsWith(".js")) {
    const isEsm = group === "main-asar" || rel.startsWith("dist/notification/");
    verifyJsSyntax(`${group}/${rel}`, content, isEsm);
  }
  if (group === "main-asar") {
    mainReplacements.set(rel, Buffer.from(content, "utf8"));
  } else {
    rootReplacements.set(rel, Buffer.from(content, "utf8"));
  }
}

// Clean up temporary verify folder
fs.rmSync(path.join(ROOT, "dist/_verify"), { recursive: true, force: true });

// 10. Surgically repack both ASARs
console.log(`\nRepacking main/app.asar (${mainReplacements.size} patched files)...`);
const mainRes = repackAsar(MAIN_SRC_ASAR, DIST_MAIN_ASAR, mainReplacements);
console.log("  main/app.asar:", mainRes);

console.log(`Repacking root app.asar (${rootReplacements.size} patched files)...`);
const rootRes = repackAsar(ROOT_SRC_ASAR, DIST_ROOT_ASAR, rootReplacements);
console.log("  root app.asar:", rootRes);

console.log("\n[SUCCESS] Build complete! Outputs:");
console.log(`  - ${DIST_MAIN_ASAR}`);
console.log(`  - ${DIST_ROOT_ASAR}`);
