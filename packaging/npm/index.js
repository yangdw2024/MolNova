"use strict";

const crypto = require("crypto");
const fs = require("fs");
const https = require("https");
const os = require("os");
const path = require("path");
const { spawn, spawnSync } = require("child_process");

const VERSION = "4.2.0";
const ASSET_URL = `https://github.com/yangdw2024/MolNova/releases/download/v${VERSION}/MolNova-portable.zip`;
const ASSET_SHA256 = "d3591034aa0930bb9956b0abbbfb1ae8499f6f611daa3175459d9be0e293e3f0";

function defaultCacheDir() {
  const localAppData = process.env.LOCALAPPDATA || path.join(os.homedir(), "AppData", "Local");
  return path.join(localAppData, "MolNova", `v${VERSION}`);
}

function findExe(root) {
  if (!fs.existsSync(root)) return null;
  const direct = [
    path.join(root, "molnova.exe"),
    path.join(root, "MolNova-portable", "molnova.exe"),
  ];
  for (const p of direct) {
    if (fs.existsSync(p) && fs.statSync(p).isFile()) return p;
  }
  const entries = fs.readdirSync(root, { withFileTypes: true });
  for (const ent of entries) {
    if (ent.isDirectory()) {
      const found = findExe(path.join(root, ent.name));
      if (found) return found;
    }
  }
  return null;
}

function downloadFile(url, dest, redirects = 0) {
  if (redirects > 8) {
    return Promise.reject(new Error("Too many HTTP redirects while downloading MolNova"));
  }
  return new Promise((resolve, reject) => {
    https
      .get(url, { headers: { "User-Agent": `molnova-npm/${VERSION}` } }, (res) => {
        if (res.statusCode >= 300 && res.statusCode < 400 && res.headers.location) {
          res.resume();
          resolve(downloadFile(res.headers.location, dest, redirects + 1));
          return;
        }
        if (res.statusCode !== 200) {
          res.resume();
          reject(new Error(`HTTP ${res.statusCode} downloading ${url}`));
          return;
        }
        const out = fs.createWriteStream(dest);
        res.pipe(out);
        out.on("finish", () => out.close(resolve));
        out.on("error", reject);
      })
      .on("error", reject);
  });
}

function sha256File(filePath) {
  return crypto.createHash("sha256").update(fs.readFileSync(filePath)).digest("hex").toLowerCase();
}

async function ensureBinary(cacheDir = defaultCacheDir()) {
  if (process.platform !== "win32") {
    throw new Error(
      `MolNova v${VERSION} native desktop binary is currently built for Windows x64 (detected ${process.platform} ${process.arch}). See https://github.com/yangdw2024/MolNova.`
    );
  }

  const localAppData = process.env.LOCALAPPDATA || path.join(os.homedir(), "AppData", "Local");
  const installed = path.join(localAppData, "Programs", "MolNova", "molnova.exe");
  if (fs.existsSync(installed)) return installed;

  const existing = findExe(cacheDir);
  if (existing) return existing;

  fs.mkdirSync(cacheDir, { recursive: true });
  const zipPath = path.join(cacheDir, "MolNova-portable.zip");
  const tmpPath = path.join(cacheDir, "MolNova-portable.zip.part");

  console.error(`Downloading MolNova v${VERSION} from ${ASSET_URL} ...`);
  await downloadFile(ASSET_URL, tmpPath);

  const actual = sha256File(tmpPath);
  if (actual !== ASSET_SHA256) {
    fs.rmSync(tmpPath, { force: true });
    throw new Error(`SHA-256 mismatch: expected ${ASSET_SHA256}, got ${actual}`);
  }
  fs.renameSync(tmpPath, zipPath);

  const expand = spawnSync(
    "powershell",
    [
      "-NoProfile",
      "-Command",
      `$ProgressPreference='SilentlyContinue'; Expand-Archive -LiteralPath '${zipPath.replace(/'/g, "''")}' -DestinationPath '${cacheDir.replace(/'/g, "''")}' -Force`,
    ],
    { stdio: "inherit" }
  );
  if (expand.status !== 0) {
    throw new Error(`Failed to extract ${zipPath} (exit ${expand.status})`);
  }

  const exe = findExe(cacheDir);
  if (!exe) {
    throw new Error(`molnova.exe not found after extracting ${zipPath}`);
  }
  return exe;
}

async function launch(args = []) {
  if (args.length === 1 && args[0] === "--version") {
    console.log(`molnova ${VERSION}`);
    return 0;
  }
  const downloadOnly = args.includes("--download-only");
  const forwardArgs = args.filter((a) => a !== "--download-only");

  const exe = await ensureBinary();
  if (downloadOnly) {
    console.log(exe);
    return 0;
  }

  return new Promise((resolve, reject) => {
    const child = spawn(exe, forwardArgs, { stdio: "inherit" });
    child.on("error", reject);
    child.on("close", (code) => resolve(code == null ? 0 : code));
  });
}

module.exports = { VERSION, ensureBinary, launch };
