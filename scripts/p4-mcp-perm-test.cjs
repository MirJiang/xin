// MCP permission test: 权限是二元的（允许就执行，不允许就报错），没有审批队列。
// Covers: policy gate, per-tool allow override, per-tool deny override, master switch.
const { spawn } = require("child_process");
const fs = require("fs");
const path = require("path");

const EXE = process.argv[2] || path.join(__dirname, "..", "src-tauri", "target", "debug", "xin-mcp.exe");
const WS = path.join(process.env.TEMP, "xin-mcp-perm");
fs.rmSync(WS, { recursive: true, force: true });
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

const kids = [];
function writeCfg(mcp) {
  fs.writeFileSync(cfgPath, JSON.stringify({ workspace: WS, mcp }));
}

/** Fresh MCP stdio session (config is read at startup, so each scenario needs its own). */
function session() {
  const child = spawn(EXE, ["--mcp"], { stdio: ["pipe", "pipe", "inherit"] });
  kids.push(child);
  let buf = "";
  const pend = new Map();
  let nid = 1;
  child.stdout.on("data", (d) => {
    buf += d;
    let i;
    while ((i = buf.indexOf("\n")) >= 0) {
      const l = buf.slice(0, i).trim();
      buf = buf.slice(i + 1);
      if (!l) continue;
      const m = JSON.parse(l);
      if (m.id && pend.has(m.id)) {
        pend.get(m.id)(m);
        pend.delete(m.id);
      }
    }
  });
  const rpc = (method, params) =>
    new Promise((res, rej) => {
      const id = nid++;
      pend.set(id, res);
      child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
      setTimeout(() => rej(new Error("timeout " + method)), 15000);
    });
  const tool = async (name, args) => {
    const r = await rpc("tools/call", { name, arguments: args || {} });
    const text = r.result.content[0].text;
    let json = null;
    try {
      json = JSON.parse(text);
    } catch {}
    return { isError: !!r.result.isError, text, json };
  };
  return { rpc, tool, kill: () => child.kill() };
}

const assert = (c, m) => {
  if (!c) throw new Error("ASSERT FAIL: " + m);
  console.log("ok -", m);
};

(async () => {
  // 1) policy=read blocks writes, allows reads
  writeCfg({ enabled: true, policy: "read", tools: {} });
  let s = session();
  await s.rpc("initialize", {});
  let r = await s.tool("create_page", { title: "不该被创建" });
  assert(r.isError && r.text.includes("只读"), "read policy blocks create_page: " + r.text.slice(0, 50));
  r = await s.tool("list_pages", {});
  assert(!r.isError, "read policy allows list_pages");
  s.kill();

  // 2) per-tool override allows create_page under read policy
  writeCfg({ enabled: true, policy: "read", tools: { create_page: true } });
  s = session();
  await s.rpc("initialize", {});
  r = await s.tool("create_page", { title: "被允许的页面", markdown: "# 允许\n" });
  assert(!r.isError && r.json?.id > 0, "per-tool allow lets create_page through");
  s.kill();

  // 3) master switch off denies everything
  writeCfg({ enabled: false, policy: "all", tools: {} });
  s = session();
  await s.rpc("initialize", {});
  r = await s.tool("list_pages", {});
  assert(r.isError && r.text.includes("已禁用"), "disabled MCP denies even reads");
  s.kill();

  // 4) policy=rw applies writes immediately — no queue, no approval handshake
  writeCfg({ enabled: true, policy: "rw", tools: {} });
  s = session();
  await s.rpc("initialize", {});
  r = await s.tool("create_page", { title: "立即创建", markdown: "# 立即\n" });
  assert(!r.isError, "rw policy runs create_page directly");
  assert(r.json?.queued === undefined, "no queued/approval response any more");
  assert(r.json?.id > 0, "tool returns the created page");
  assert(fs.existsSync(path.join(WS, "pages", "立即创建.md")), "write landed on disk right away");
  const tools = await s.rpc("tools/list", {});
  const names = tools.result.tools.map((t) => t.name);
  assert(!names.includes("list_pending"), "list_pending tool is gone");
  const perms = await s.tool("mcp_permissions_get", {});
  assert(perms.json && perms.json.approval === undefined, "settings no longer expose approval");
  s.kill();

  // 5) per-tool deny wins even when the policy allows everything
  writeCfg({ enabled: true, policy: "all", tools: { create_page: false } });
  s = session();
  await s.rpc("initialize", {});
  r = await s.tool("create_page", { title: "被单独禁用" });
  assert(r.isError && r.text.includes("单独禁用"), "per-tool deny blocks create_page under policy=all");
  r = await s.tool("list_pages", {});
  assert(!r.isError, "other tools still allowed");
  s.kill();

  console.log("ALL MCP PERMISSION TESTS PASSED");
  for (const k of kids) {
    try {
      k.kill();
    } catch {}
  }
  await new Promise((r3) => setTimeout(r3, 800));
  for (let i = 0; i < 6; i++) {
    try {
      fs.rmSync(WS, { recursive: true, force: true });
      break;
    } catch {
      await new Promise((r4) => setTimeout(r4, 400));
    }
  }
  process.exit(0);
})().catch((e) => {
  console.error("TEST FAILED:", e.message);
  for (const k of kids) {
    try {
      k.kill();
    } catch {}
  }
  process.exit(1);
});
