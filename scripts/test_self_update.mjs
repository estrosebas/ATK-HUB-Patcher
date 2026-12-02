import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";

const ROOT = path.resolve(import.meta.dir, "..");
const SRC_EXE = path.join(ROOT, "patcher/target/release/ATK-HUB-Patcher.exe");
const TEST_DIR = path.join(ROOT, "dist/_e2e_update_test");

function sha256(bufOrPath) {
  const b = Buffer.isBuffer(bufOrPath) ? bufOrPath : fs.readFileSync(bufOrPath);
  return crypto.createHash("sha256").update(b).digest("hex");
}

async function runExe(exe, args) {
  const proc = Bun.spawn([exe, ...args], { stdout: "pipe", stderr: "pipe" });
  const exitCode = await proc.exited;
  return exitCode;
}

fs.rmSync(TEST_DIR, { recursive: true, force: true });
fs.mkdirSync(TEST_DIR, { recursive: true });

const origBuf = fs.readFileSync(SRC_EXE);
const origSha = sha256(origBuf);

// Create a distinct valid PE ("v1.2.0") by appending a harmless PE overlay marker
const v120Buf = Buffer.concat([origBuf, Buffer.from("ATK_HUB_PATCHER_E2E_V1_2_0_OK___", "utf8")]);
const v120Sha = sha256(v120Buf);

const testExe = path.join(TEST_DIR, "ATK-HUB-Patcher.exe");
fs.copyFileSync(SRC_EXE, testExe);

let currentManifest = {};
const server = Bun.serve({
  hostname: "127.0.0.1",
  port: 0,
  fetch(req) {
    const u = new URL(req.url);
    if (u.pathname === "/manifest.json") {
      return new Response(JSON.stringify(currentManifest), {
        headers: { "Content-Type": "application/json" },
      });
    }
    if (u.pathname === "/ATK-HUB-Patcher.exe") {
      return new Response(v120Buf, {
        headers: {
          "Content-Type": "application/octet-stream",
          "Content-Length": String(v120Buf.length),
        },
      });
    }
    return new Response("Not Found", { status: 404 });
  },
});

const baseUrl = `http://127.0.0.1:${server.port}`;
console.log(`Local mock GitHub Release server running at ${baseUrl}`);

try {
  // Test A: Embedded version & repo
  console.log("\n=== A. Verifying embedded version & repo ===");
  const codeA = await runExe(testExe, ["--dir", TEST_DIR, "--cli-version"]);
  if (codeA !== 0) throw new Error(`--cli-version failed with exit ${codeA}`);
  const verOut = fs.readFileSync(path.join(TEST_DIR, "cli_result.txt"), "utf8");
  console.log(verOut.trim());
  if (!verOut.includes("version=1.1.0") || !verOut.includes("repo=estrosebas/ATK-HUB-Patcher")) {
    throw new Error("Embedded version or repo mismatch!");
  }

  // Test B: Up-to-date check (remote == local 1.1.0)
  console.log("\n=== B. Testing up-to-date check (1.1.0 == 1.1.0) ===");
  currentManifest = {
    version: "1.1.0",
    download_url: `${baseUrl}/ATK-HUB-Patcher.exe`,
    sha256: v120Sha,
    size_bytes: v120Buf.length,
  };
  const upToDateCode = await runExe(testExe, [
    "--dir",
    TEST_DIR,
    "--manifest-url",
    `${baseUrl}/manifest.json`,
    "--cli-check-update",
  ]);
  if (upToDateCode !== 10) {
    const out = fs.existsSync(path.join(TEST_DIR, "cli_result.txt"))
      ? fs.readFileSync(path.join(TEST_DIR, "cli_result.txt"), "utf8")
      : "(no cli_result.txt)";
    throw new Error(`Expected exit code 10 (UP_TO_DATE), got ${upToDateCode}. Output: ${out}`);
  }
  console.log("  [OK] Correctly reported UP_TO_DATE (exit 10)");

  // Test C: Tampered SHA-256 rejection
  console.log("\n=== C. Testing tampered SHA-256 rejection ===");
  currentManifest = {
    version: "1.2.0",
    download_url: `${baseUrl}/ATK-HUB-Patcher.exe`,
    sha256: "0000000000000000000000000000000000000000000000000000000000000000",
    size_bytes: v120Buf.length,
    notes: "Tampered test",
  };
  const tamperCode = await runExe(testExe, [
    "--dir",
    TEST_DIR,
    "--manifest-url",
    `${baseUrl}/manifest.json`,
    "--cli-self-update",
  ]);
  const tamperLog = fs.readFileSync(path.join(TEST_DIR, "cli_result.txt"), "utf8");
  if (tamperCode !== 1 || !tamperLog.includes("SHA-256")) {
    throw new Error(`Expected SHA-256 failure, got code=${tamperCode}: ${tamperLog}`);
  }
  if (sha256(testExe) !== origSha || fs.existsSync(`${testExe}.new`) || fs.existsSync(`${testExe}.old`)) {
    throw new Error("Tampered update left residue or altered executable!");
  }
  console.log("  [OK] Tampered SHA-256 rejected cleanly, original EXE untouched!");

  // Test D: Full real self-update (download -> verify SHA-256 -> swap -> relaunch -> delete .old)
  console.log("\n=== D. Testing full self-update (download -> SHA-256 -> atomic swap -> relaunch -> cleanup .old) ===");
  currentManifest = {
    version: "1.2.0",
    download_url: `${baseUrl}/ATK-HUB-Patcher.exe`,
    sha256: v120Sha,
    size_bytes: v120Buf.length,
    notes: "Actualización de prueba E2E v1.2.0",
  };
  fs.rmSync(path.join(TEST_DIR, "cli_result.txt"), { force: true });
  const updCode = await runExe(testExe, [
    "--dir",
    TEST_DIR,
    "--manifest-url",
    `${baseUrl}/manifest.json`,
    "--cli-self-update",
  ]);
  if (updCode !== 0) {
    const out = fs.existsSync(path.join(TEST_DIR, "cli_result.txt"))
      ? fs.readFileSync(path.join(TEST_DIR, "cli_result.txt"), "utf8")
      : "(no output)";
    throw new Error(`--cli-self-update failed with ${updCode}: ${out}`);
  }

  // Wait up to 4 seconds for the relaunched new EXE to finish cleanup of .old
  const deadline = Date.now() + 4000;
  while (Date.now() < deadline && fs.existsSync(`${testExe}.old`)) {
    await Bun.sleep(100);
  }

  const finalSha = sha256(testExe);
  const oldExists = fs.existsSync(`${testExe}.old`);
  const newExists = fs.existsSync(`${testExe}.new`);
  const relaunchedResult = fs.readFileSync(path.join(TEST_DIR, "cli_result.txt"), "utf8");

  console.log("  Original EXE SHA-256:", origSha.slice(0, 16) + "...");
  console.log("  Expected v1.2.0 SHA: ", v120Sha.slice(0, 16) + "...");
  console.log("  Actual EXE SHA-256:  ", finalSha.slice(0, 16) + "...");
  console.log("  .old exists?", oldExists, "| .new exists?", newExists);

  if (finalSha !== v120Sha) {
    throw new Error("EXE was NOT replaced with v1.2.0 binary!");
  }
  if (oldExists || newExists) {
    throw new Error(`Temp files were not cleaned up: .old=${oldExists}, .new=${newExists}`);
  }
  if (!relaunchedResult.includes("version=1.1.0")) {
    throw new Error(`Relaunched EXE did not run cleanly: ${relaunchedResult}`);
  }
  console.log("  [OK] Self-update swapped running EXE byte-for-byte, relaunched new EXE, and deleted .old!");
  console.log("\n=== ALL AUTO-UPDATER E2E TESTS PASSED 100% ===");
} finally {
  server.stop(true);
  fs.rmSync(TEST_DIR, { recursive: true, force: true });
}
