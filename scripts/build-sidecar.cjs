// Build the standalone MCP binary and place it where Tauri expects a sidecar:
//   src-tauri/binaries/xin-mcp-<target-triple>[.exe]
// Tauri's `externalBin` entry is `binaries/xin-mcp`.
//
// tauri-build validates that the sidecar exists *before* compiling, so bootstrap a
// placeholder (or the previous debug build) first, then overwrite it with the real one.
const { execFileSync } = require("child_process");
const fs = require("fs");
const path = require("path");

const root = path.join(__dirname, "..");
const manifest = path.join(root, "src-tauri", "Cargo.toml");
const release = process.argv.includes("--release");
const profile = release ? "release" : "debug";

const rustc = execFileSync("rustc", ["-vV"], { encoding: "utf8" });
const triple = /host:\s*(\S+)/.exec(rustc)?.[1];
if (!triple) throw new Error("cannot determine rustc host triple");

const ext = process.platform === "win32" ? ".exe" : "";
const dir = path.join(root, "src-tauri", "binaries");
fs.mkdirSync(dir, { recursive: true });
const dst = path.join(dir, `xin-mcp-${triple}${ext}`);
const built = path.join(root, "src-tauri", "target", profile, `xin-mcp${ext}`);
if (!fs.existsSync(dst)) {
  if (fs.existsSync(built)) {
    fs.copyFileSync(built, dst);
  } else {
    // Only satisfies tauri-build's existence check; replaced right after cargo.
    fs.writeFileSync(dst, "");
  }
}

execFileSync(
  "cargo",
  ["build", "--manifest-path", manifest, "--bin", "xin-mcp", ...(release ? ["--release"] : [])],
  { stdio: "inherit", cwd: root }
);

fs.copyFileSync(built, dst);
if (process.platform !== "win32") fs.chmodSync(dst, 0o755);
console.log(`sidecar: ${dst}`);
