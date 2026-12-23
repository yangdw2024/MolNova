"use strict";

const crypto = require("crypto");
const fs = require("fs");
const https = require("https");
const os = require("os");
const path = require("path");
const { spawn, spawnSync } = require("child_process");

const VERSION = "4.3.0";
const RELEASE_BASE = `https://github.com/yangdw2024/MolNova/releases/download/v${VERSION}`;

function platformAsset() {
  if (process.platform === "win32" && process.arch === "x64") {
    return { asset: `MolNova-v${VERSION}-windows-x86_64.zip`, bin: "molnova.exe" };
  }
  if (process.platform === "linux" && process.arch === "x64") {
    return { asset: `MolNova-v${VERSION}-linux-x86_64.tar.gz`, bin: "molnova" };
  }
  if (process.platform === "darwin" && process.arch === "arm64") {
    return { asset: `MolNova-v${VERSION}-macos-arm64.tar.gz`, bin: "molnova" };
  }
  if (process.platform === "darwin" && process.arch === "x64") {
    return { asset: `MolNova-v${VERSION}-macos-x86_64.tar.gz`, bin: "molnova" };
  }
  throw new Error(
    `No prebuilt MolNova v${VERSION} binary for ${process.platform} ${process.arch}. See https://github.com/yangdw2024/MolNova.`
  );
}

function defaultCacheDir() {
  if (process.platform === "win32") {
    const base = process.env.LOCALAPPDATA || path.join(os.homedir(), "AppData", "Local");
    return path.join(base, "MolNova", `v${VERSION}`);
  }
  const base = process.env.XDG_CACHE_HOME || path.join(os.homedir(), ".cache");
  return path.join(base, "molnova", `v${VERSION}`);
}

function findBinary(root, binName) {
  if (!fs.existsSync(root)) return null;
  const entries = fs.readdirSync(root, { withFileTypes: true });
  for (const ent of entries) {
    const full = path.join(root, ent.name);
    if (ent.isFile() && ent.name === binName) return full;
    if (ent.isDirectory()) {
      const found = findBinary(full, binName);
      if (found) return found;
    }
  }
  return null;
}

function fetchBuffer(url, redirects = 0) {
  if (redirects > 8) return Promise.reject(new Error("Too many HTTP redirects"));
  return new Promise((resolve, reject) => {
    https
      .get(url, { headers: { "User-Agent": `molnova-npm/${VERSION}` } }, (res) => {
        if (res.statusCode >= 300 && res.statusCode < 400 && res.headers.location) {
          res.resume();
          resolve(fetchBuffer(res.headers.location, redirects + 1));
          return;
        }
        if (res.statusCode !== 200) {
          res.resume();
          reject(new Error(`HTTP ${res.statusCode} fetching ${url}`));
          return;
        }
        const chunks = [];
        res.on("data", (c) => chunks.push(c));
        res.on("end", () => resolve(Buffer.concat(chunks)));
        res.on("error", reject);
      })
      .on("error", reject);
  });
}

function downloadFile(url, dest, redirects = 0) {
  if (redirects > 8) return Promise.reject(new Error("Too many HTTP redirects"));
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

async function fetchExpectedSha256(assetName) {
  const buf = await fetchBuffer(`${RELEASE_BASE}/SHA256SUMS.txt`);
  for (const line of buf.toString("utf8").split(/\r?\n/)) {
    const parts = line.trim().split(/\s+/);
    if (parts.length >= 2 && parts[parts.length - 1].replace(/^\*/, "") === assetName) {
      return parts[0].toLowerCase();
    }
  }
  throw new Error(`Checksum for ${assetName} not found in SHA256SUMS.txt`);
}

async function ensureBinary(cacheDir = defaultCacheDir()) {
  const { asset, bin } = platformAsset();
  if (process.platform === "win32") {
    const localAppData = process.env.LOCALAPPDATA || path.join(os.homedir(), "AppData", "Local");
    const installed = path.join(localAppData, "Programs", "MolNova", bin);
    if (fs.existsSync(installed)) return installed;
  }

  const existing = findBinary(cacheDir, bin);
  if (existing) return existing;

  fs.mkdirSync(cacheDir, { recursive: true });
  const archivePath = path.join(cacheDir, asset);
  const tmpPath = path.join(cacheDir, `${asset}.part`);

  console.error(`Downloading MolNova v${VERSION} (${asset}) ...`);
  const expected = await fetchExpectedSha256(asset);
  await downloadFile(`${RELEASE_BASE}/${asset}`, tmpPath);

  const actual = sha256File(tmpPath);
  if (actual !== expected) {
    fs.rmSync(tmpPath, { force: true });
    throw new Error(`SHA-256 mismatch for ${asset}: expected ${expected}, got ${actual}`);
  }
  fs.renameSync(tmpPath, archivePath);

  const extract = asset.endsWith(".zip")
    ? spawnSync(
        "powershell",
        [
          "-NoProfile",
          "-Command",
          `$ProgressPreference='SilentlyContinue'; Expand-Archive -LiteralPath '${archivePath.replace(/'/g, "''")}' -DestinationPath '${cacheDir.replace(/'/g, "''")}' -Force`,
        ],
        { stdio: "inherit" }
      )
    : spawnSync("tar", ["-xzf", archivePath, "-C", cacheDir], { stdio: "inherit" });

  if (extract.status !== 0) {
    throw new Error(`Failed to extract ${archivePath} (exit ${extract.status})`);
  }

  const binary = findBinary(cacheDir, bin);
  if (!binary) throw new Error(`${bin} not found after extracting ${archivePath}`);
  if (process.platform !== "win32") {
    fs.chmodSync(binary, 0o755);
    if (process.platform === "darwin") {
      console.error(
        `Note: if macOS Gatekeeper blocks unsigned builds, run: xattr -d com.apple.quarantine "${binary}"`
      );
    }
  }
  return binary;
}

async function launch(args = []) {
  if (args.length === 1 && args[0] === "--version") {
    console.log(`molnova ${VERSION}`);
    return 0;
  }
  const downloadOnly = args.includes("--download-only");
  const selfTest = args.includes("--self-test");
  const forwardArgs = args.filter((a) => a !== "--download-only");
  const binary = await ensureBinary();
  if (downloadOnly) {
    console.log(binary);
    return 0;
  }
  const runArgs = selfTest ? ["--diagnose-json", "-"] : forwardArgs;
  return new Promise((resolve) => {
    const child = spawn(binary, runArgs, { stdio: "inherit" });
    child.on("close", (code) => resolve(code == null ? 1 : code));
  });
}

module.exports = { VERSION, ensureBinary, launch, platformAsset };
