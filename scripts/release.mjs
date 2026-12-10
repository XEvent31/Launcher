// Builds a signed Kerto installer and writes latest.json beside it: the file the
// updater reads. Upload both to a GitHub release tagged v<version>.
//
//   npm run release -- "Bu sürümde neler var"
//
// The signing key is read from ~/.tauri/kerto.key (or TAURI_SIGNING_PRIVATE_KEY).
// Losing it means installed copies can never be updated again: keep a backup.
import { execSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const REPO = "XEVENT31/Launcher";
const root = join(import.meta.dirname, "..");
const conf = JSON.parse(readFileSync(join(root, "src-tauri", "tauri.conf.json"), "utf8"));
const version = conf.version;
const notes = process.argv[2] ?? "";

const env = { ...process.env };
if (!env.TAURI_SIGNING_PRIVATE_KEY) {
  const key = join(homedir(), ".tauri", "kerto.key");
  if (!existsSync(key)) throw new Error(`no signing key at ${key}`);
  env.TAURI_SIGNING_PRIVATE_KEY = key;
  env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ??= "";
}
execSync("npx tauri build", { cwd: root, env, stdio: "inherit" });

const dir = join(root, "src-tauri", "target", "release", "bundle", "nsis");
const setup = `${conf.productName}_${version}_x64-setup.exe`;
const signature = readFileSync(join(dir, `${setup}.sig`), "utf8").trim();
const latest = {
  version,
  notes,
  pub_date: new Date().toISOString(),
  platforms: {
    "windows-x86_64": {
      signature,
      url: `https://github.com/${REPO}/releases/download/v${version}/${setup}`,
    },
  },
};
writeFileSync(join(dir, "latest.json"), JSON.stringify(latest, null, 2) + "\n");
console.log(`\nv${version}: upload these two files to a GitHub release tagged v${version}:\n  ${join(dir, setup)}\n  ${join(dir, "latest.json")}`);
