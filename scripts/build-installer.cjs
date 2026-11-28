// 编译 Inno Setup 安装器（Windows only）。
//
// 前置：先构建好 release 二进制（`tauri build --no-bundle`）。
// 用法：node scripts/build-installer.cjs
//
// 环境变量：
//   INNO_SETUP_ISCC   指定 ISCC.exe（默认自动找 Program Files / LocalAppData）
//   XIN_SKIP_WEBVIEW2 设为 1 时不下载 WebView2 bootstrapper（安装时缺运行时会提示手动安装）
const fs = require("fs");
const path = require("path");
const https = require("https");
const { execFileSync } = require("child_process");

const root = path.join(__dirname, "..");
const confPath = path.join(root, "src-tauri", "tauri.conf.json");
const conf = JSON.parse(fs.readFileSync(confPath, "utf8"));
const version = conf.version;
const srcDir = path.join(root, "src-tauri", "target", "release");
const outDir = path.join(srcDir, "bundle", "inno");
const installerDir = path.join(__dirname, "installer");
const assetsDir = path.join(installerDir, "assets");
const issPath = path.join(installerDir, "xin.iss");

const WEBVIEW2_URL = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

function fail(message) {
  console.error(`\n[installer] ${message}`);
  process.exit(1);
}

function findIscc() {
  const candidates = [
    process.env.INNO_SETUP_ISCC,
    "C:\\Program Files (x86)\\Inno Setup 6\\ISCC.exe",
    "C:\\Program Files\\Inno Setup 6\\ISCC.exe",
    path.join(process.env.LOCALAPPDATA || "", "Programs", "Inno Setup 6", "ISCC.exe"),
  ].filter(Boolean);
  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) return candidate;
  }
  fail(
    "找不到 Inno Setup 6 的 ISCC.exe。\n" +
      "  安装：winget install --id JRSoftware.InnoSetup -e\n" +
      "  或设置环境变量 INNO_SETUP_ISCC 指向 ISCC.exe。"
  );
}

function ensureBinaries() {
  const gui = path.join(srcDir, "xin.exe");
  if (!fs.existsSync(gui)) {
    fail(`缺少 ${gui}。先运行：pnpm tauri build --no-bundle`);
  }
  const mcp = path.join(srcDir, "xin-mcp.exe");
  if (!fs.existsSync(mcp)) {
    // `--no-bundle` 时 Tauri 可能不把 sidecar 复制到 target/release，从 binaries 兜底。
    const binariesDir = path.join(root, "src-tauri", "binaries");
    const candidate = fs.readdirSync(binariesDir).find((name) => /^xin-mcp-.*\.exe$/.test(name));
    if (!candidate) fail(`缺少 ${mcp}，且 src-tauri/binaries 下没有 xin-mcp-*.exe。`);
    fs.copyFileSync(path.join(binariesDir, candidate), mcp);
    console.log(`[installer] sidecar: 从 ${candidate} 复制到 target/release`);
  }
  for (const file of [gui, mcp]) {
    const size = fs.statSync(file).size;
    if (size < 1_000_000) fail(`${file} 只有 ${size} 字节，像是占位文件；请重新构建 release。`);
  }
}

function download(url, dest, redirects = 0) {
  return new Promise((resolve, reject) => {
    if (redirects > 5) return reject(new Error("重定向次数过多"));
    const req = https.get(url, { timeout: 60_000 }, (res) => {
      if ([301, 302, 303, 307, 308].includes(res.statusCode) && res.headers.location) {
        res.resume();
        return download(new URL(res.headers.location, url).toString(), dest, redirects + 1)
          .then(resolve, reject);
      }
      if (res.statusCode !== 200) {
        res.resume();
        return reject(new Error(`HTTP ${res.statusCode}`));
      }
      const tmp = `${dest}.tmp`;
      const out = fs.createWriteStream(tmp);
      res.pipe(out);
      out.on("finish", () => out.close(() => {
        fs.renameSync(tmp, dest);
        resolve();
      }));
      out.on("error", reject);
    });
    req.on("error", reject);
    req.on("timeout", () => req.destroy(new Error("下载超时")));
  });
}

async function ensureWebView2Bootstrapper() {
  if (process.env.XIN_SKIP_WEBVIEW2 === "1") {
    console.log("[installer] XIN_SKIP_WEBVIEW2=1，不下载 WebView2 bootstrapper");
    return null;
  }
  const cacheDir = path.join(root, "src-tauri", "target", "webview2");
  const dest = path.join(cacheDir, "MicrosoftEdgeWebview2Setup.exe");
  fs.mkdirSync(cacheDir, { recursive: true });

  const valid = () => {
    if (!fs.existsSync(dest)) return false;
    const stat = fs.statSync(dest);
    if (stat.size < 1_000_000) return false;
    const fd = fs.openSync(dest, "r");
    try {
      const head = Buffer.alloc(2);
      fs.readSync(fd, head, 0, 2, 0);
      return head.toString("latin1") === "MZ";
    } finally {
      fs.closeSync(fd);
    }
  };

  if (valid()) {
    console.log(`[installer] WebView2 bootstrapper: 使用缓存 ${dest}`);
    return dest;
  }

  try {
    console.log("[installer] 下载 WebView2 bootstrapper…");
    await download(WEBVIEW2_URL, dest);
    if (!valid()) throw new Error("下载内容不是有效的 exe");
    console.log(`[installer] WebView2 bootstrapper: ${dest}`);
    return dest;
  } catch (error) {
    console.warn(`[installer] 警告：WebView2 bootstrapper 下载失败（${error.message}）。`);
    console.warn("[installer] 安装器仍可构建；目标机器缺少 WebView2 时会提示用户手动安装。");
    fs.rmSync(dest, { force: true });
    return null;
  }
}

function cleanOldOutput() {
  fs.mkdirSync(outDir, { recursive: true });
  for (const name of fs.readdirSync(outDir)) {
    if (/^xin_.*_x64-setup\.exe$/i.test(name) || name.endsWith(".tmp")) {
      fs.rmSync(path.join(outDir, name), { force: true });
    }
  }
}

async function main() {
  if (process.platform !== "win32") fail("Inno Setup 安装器只支持 Windows。");
  ensureBinaries();
  const iscc = findIscc();
  const bootstrapper = await ensureWebView2Bootstrapper();
  cleanOldOutput();

  const args = [
    `/DAppVersion=${version}`,
    `/DSourceDir=${srcDir}`,
    `/DOutputDir=${outDir}`,
    `/DIconFile=${path.join(root, "src-tauri", "icons", "icon.ico")}`,
    `/DWizardImage=${path.join(assetsDir, "welcome.png")}`,
    `/DSmallImage=${path.join(assetsDir, "wizard-small.png")}`,
    `/DLangFile=${path.join(installerDir, "ChineseSimplified.isl")}`,
  ];
  if (bootstrapper) args.push(`/DWebView2Bootstrapper=${bootstrapper}`);
  args.push(issPath);

  console.log(`[installer] ${iscc}`);
  console.log(`[installer] version=${version}`);
  try {
    execFileSync(iscc, args, { stdio: "inherit", cwd: root });
  } catch (error) {
    fail(`ISCC 编译失败（退出码 ${error.status ?? "?"}）。`);
  }

  const output = path.join(outDir, `xin_${version}_x64-setup.exe`);
  if (!fs.existsSync(output)) fail(`编译结束但找不到产物：${output}`);
  const size = fs.statSync(output).size;
  console.log(`\n[installer] 产物：${output}`);
  console.log(`[installer] 大小：${(size / 1024 / 1024).toFixed(2)} MB`);
}

main().catch((error) => fail(error.stack || String(error)));
