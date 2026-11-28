// P3 real-data test: git file-level sync through the bridge-free CLI path.
// Creates a temp workspace + bare remote, then drives sync via xin.exe --bridge HTTP.
const { spawn, execFileSync } = require("child_process");
const fs = require("fs");
const path = require("path");
const http = require("http");

const EXE = process.argv[2] || path.join(__dirname, "..", "src-tauri", "target", "debug", "xin.exe");
const ROOT = path.join(process.env.TEMP, "xin-p3-sync");
const WS = path.join(ROOT, "ws");
const REMOTE = path.join(ROOT, "remote.git");
const PORT = 8798;

fs.rmSync(ROOT, { recursive: true, force: true });
fs.mkdirSync(path.join(WS, "pages"), { recursive: true });
fs.mkdirSync(path.join(WS, ".app"), { recursive: true });

const cfgPath = path.join(process.env.APPDATA, "xin", "config.json");
const saved = require("./cfg-guard.cjs").safeSaveCfg().raw;
const restore = () => {
  try {
    if (saved !== null) fs.writeFileSync(cfgPath, saved);
    else fs.rmSync(cfgPath, { force: true });
  } catch {}
};
process.on("exit", restore);
fs.writeFileSync(cfgPath, JSON.stringify({ workspace: WS }));

const sh = (cmd, args, cwd = ROOT) =>
  execFileSync(cmd, args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();

let child;
const post = (name, body) =>
  new Promise((resolve, reject) => {
    const data = JSON.stringify(body || {});
    const req = http.request(
      { host: "127.0.0.1", port: PORT, path: `/cmd/${name}`, method: "POST", headers: { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(data) } },
      (res) => {
        let out = "";
        res.on("data", (d) => (out += d));
        res.on("end", () => {
          const j = JSON.parse(out);
          if (j.ok) resolve(j.value);
          else reject(new Error(j.error));
        });
      }
    );
    req.on("error", reject);
    req.write(data);
    req.end();
  });

const assert = (c, m) => {
  if (!c) throw new Error("ASSERT FAIL: " + m);
  console.log("ok -", m);
};

(async () => {
  // bare remote that both "machines" push to
  sh("git", ["init", "--bare", "-b", "main", REMOTE], ROOT);

  child = spawn(EXE, ["--bridge", String(PORT)], { stdio: ["ignore", "ignore", "inherit"] });
  await new Promise((r) => setTimeout(r, 2500));

  let st = await post("sync_status");
  assert(st.initialized === false, "workspace starts un-initialized");

  // operations before init must fail loudly
  let failed = false;
  try {
    await post("sync_commit", { message: "x" });
  } catch (e) {
    failed = String(e).includes("not a git repository");
  }
  assert(failed, "commit before init reports an explicit error");

  st = await post("sync_init");
  assert(st.initialized === true && st.branch === "main", "init creates main branch + initial commit");
  assert(fs.existsSync(path.join(WS, ".gitignore")), ".gitignore written (excludes search index)");
  const ignore = fs.readFileSync(path.join(WS, ".gitignore"), "utf8");
  assert(ignore.includes(".app/search-index/"), ".gitignore excludes .app/search-index/");
  assert(ignore.includes(".app/index.sqlite-wal") && ignore.includes(".app/index.sqlite-shm"), ".gitignore excludes SQLite WAL side files");

  st = await post("sync_set_remote", { url: REMOTE });
  assert(st.remote === REMOTE, "remote set");

  // content change → dirty → commit → push
  fs.mkdirSync(path.join(WS, "pages"), { recursive: true });
  fs.writeFileSync(path.join(WS, "pages", "同步笔记.md"), "# 同步笔记\n\n来自 P3 的真实内容。\n");
  st = await post("sync_status");
  assert(st.dirty > 0, "status shows pending changes: " + st.dirty);

  st = await post("sync_commit", { message: "add 同步笔记" });
  assert(st.dirty === 0, "commit clears pending changes");

  // committing again with nothing staged must say so instead of silently no-oping
  let noop = false;
  try {
    await post("sync_commit", { message: "again" });
  } catch (e) {
    noop = String(e).includes("没有需要提交的变更");
  }
  assert(noop, "empty commit is reported as such");

  st = await post("sync_push");
  assert(st.ahead === 0, "push leaves nothing ahead");
  const remoteLog = sh("git", ["--git-dir", REMOTE, "log", "--oneline", "-1"], ROOT);
  assert(remoteLog.includes("xin: sync") || remoteLog.includes("add 同步笔记"), "remote received the commit: " + remoteLog);

  // second workspace clones from the same remote → pull brings the page in
  const WS2 = path.join(ROOT, "ws2");
  sh("git", ["clone", REMOTE, WS2], ROOT);
  assert(fs.existsSync(path.join(WS2, "pages", "同步笔记.md")), "clone contains the synced page");
  console.log("ok - remote round trip verified (push → clone)");

  // conflict-free pull: remote gets a new commit, local pulls it (fast-forward)
  fs.writeFileSync(path.join(WS2, "pages", "远端改动.md"), "# 远端改动\n");
  sh("git", ["add", "-A"], WS2);
  sh("git", ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-m", "remote change"], WS2);
  sh("git", ["push", "origin", "main"], WS2);
  st = await post("sync_pull");
  assert(fs.existsSync(path.join(WS, "pages", "远端改动.md")), "pull fast-forwarded the remote change");

  // same file modified locally and on the remote → ff-only pull must fail loudly (no silent merge)
  fs.writeFileSync(path.join(WS, "pages", "同步笔记.md"), "# 同步笔记\n\n本地改了这行。\n");
  fs.writeFileSync(path.join(WS2, "pages", "同步笔记.md"), "# 同步笔记\n\n远端改了这行。\n");
  sh("git", ["add", "-A"], WS2);
  sh("git", ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-m", "remote edit same file"], WS2);
  sh("git", ["push", "origin", "main"], WS2);
  let conflicted = false;
  let conflictMsg = "";
  try {
    await post("sync_pull");
  } catch (e) {
    conflicted = true;
    conflictMsg = String(e);
  }
  assert(conflicted, "conflicting pull is refused, not silently merged: " + conflictMsg.slice(0, 90));
  const localKeep = fs.readFileSync(path.join(WS, "pages", "同步笔记.md"), "utf8");
  assert(localKeep.includes("本地改了这行"), "local file untouched after refused pull");

  console.log("ALL P3 GIT SYNC TESTS PASSED");
  child.kill();
  await new Promise((r) => setTimeout(r, 800));
  for (let i = 0; i < 6; i++) {
    try {
      fs.rmSync(ROOT, { recursive: true, force: true });
      break;
    } catch {
      await new Promise((r) => setTimeout(r, 400));
    }
  }
  process.exit(0);
})().catch(async (e) => {
  console.error("TEST FAILED:", e.message);
  try {
    child?.kill();
  } catch {}
  process.exit(1);
});