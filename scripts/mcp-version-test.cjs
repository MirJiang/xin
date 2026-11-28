// Regression test: `xin-mcp --version` must be fast, parseable, and completely
// side-effect free (no workspace open, no config write, no index/migration).
//
// Usage: node scripts\mcp-version-test.cjs [path\to\xin-mcp.exe]
// Default: src-tauri\target\debug\xin-mcp.exe
const { spawnSync } = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

const exe = process.argv[2] || path.join(__dirname, "..", "src-tauri", "target", "debug", "xin-mcp.exe");
if (!fs.existsSync(exe)) {
  console.error(`FAIL: binary not found: ${exe}\n  build it first: cargo build --bin xin-mcp`);
  process.exit(1);
}

const root = fs.mkdtempSync(path.join(os.tmpdir(), "xin-mcp-version-"));
const dirs = {
  APPDATA: path.join(root, "appdata"),
  LOCALAPPDATA: path.join(root, "localappdata"),
  USERPROFILE: path.join(root, "profile"),
  XIN_DATA_DIR: path.join(root, "data"),
};
for (const d of Object.values(dirs)) fs.mkdirSync(d, { recursive: true });

const run = () =>
  spawnSync(exe, ["--version"], {
    env: { ...process.env, ...dirs },
    stdio: ["ignore", "pipe", "pipe"],
    timeout: 5000,
    windowsHide: true,
  });

const fail = (msg) => {
  console.error(`FAIL: ${msg}`);
  process.exit(1);
};

const listTree = (dir) => {
  const out = [];
  const walk = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      out.push(p);
      if (e.isDirectory()) walk(p);
    }
  };
  walk(dir);
  return out;
};

const r1 = run();
if (r1.error) fail(`spawn error: ${r1.error.message}`);
if (r1.status !== 0) fail(`exit ${r1.status}; stderr=${String(r1.stderr).trim()}`);
const out = String(r1.stdout).trim();
if (!/^xin-mcp \d+\.\d+\.\d+$/.test(out)) fail(`unexpected stdout: ${JSON.stringify(out)}`);

const r2 = run();
if (r2.status !== 0 || String(r2.stdout).trim() !== out) fail("second run differs");

const leftovers = Object.values(dirs).flatMap((d) => listTree(d));
if (leftovers.length) fail(`--version created files:\n  ${leftovers.slice(0, 10).join("\n  ")}`);

fs.rmSync(root, { recursive: true, force: true });
console.log(`PASS --version  ${exe}`);
console.log(`PASS output     ${out}`);
console.log("PASS no side effects (config/workspace/index untouched)");
console.log("PASS stable across runs");
