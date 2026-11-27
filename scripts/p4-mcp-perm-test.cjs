// MCP permission + approval test: policy gate, per-tool override, queue, approve applies, reject drops.
const { spawn } = require("child_process");
const fs = require("fs");
const path = require("path");
const http = require("http");

const EXE = process.argv[2] || path.join(__dirname, "..", "src-tauri", "target", "debug", "xin.exe");
const WS = path.join(process.env.TEMP, "xin-mcp-perm");
const PORT = 8797;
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

function post(name, body) {
  return new Promise((resolve, reject) => {
    const data = JSON.stringify(body || {});
    const req = http.request(
      {
        host: "127.0.0.1",
        port: PORT,
        path: `/cmd/${name}`,
        method: "POST",
        headers: { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(data) },
        timeout: 20000,
      },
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
    req.on("timeout", () => req.destroy(new Error("http timeout " + name)));
    req.write(data);
    req.end();
  });
}

const assert = (c, m) => {
  if (!c) throw new Error("ASSERT FAIL: " + m);
  console.log("ok -", m);
};

(async () => {
  // 1) policy=read blocks writes, allows reads
  writeCfg({ enabled: true, policy: "read", tools: {}, approval: false });
  let s = session();
  await s.rpc("initialize", {});
  let r = await s.tool("create_page", { title: "不该被创建" });
  assert(r.isError && r.text.includes("只读"), "read policy blocks create_page: " + r.text.slice(0, 50));
  r = await s.tool("list_pages", {});
  assert(!r.isError, "read policy allows list_pages");
  s.kill();

  // 2) per-tool override allows create_page under read policy
  writeCfg({ enabled: true, policy: "read", tools: { create_page: true }, approval: false });
  s = session();
  await s.rpc("initialize", {});
  r = await s.tool("create_page", { title: "被允许的页面", markdown: "# 允许\n" });
  assert(!r.isError && r.json?.id > 0, "per-tool override lets create_page through");
  s.kill();

  // 3) master switch off denies everything
  writeCfg({ enabled: false, policy: "all", tools: {}, approval: false });
  s = session();
  await s.rpc("initialize", {});
  r = await s.tool("list_pages", {});
  assert(r.isError && r.text.includes("已禁用"), "disabled MCP denies even reads");
  s.kill();

  // 4) approval mode queues writes instead of applying them
  writeCfg({ enabled: true, policy: "rw", tools: {}, approval: true });
  s = session();
  await s.rpc("initialize", {});
  r = await s.tool("create_page", { title: "待审批页面", markdown: "# 待审批\n" });
  assert(!r.isError && r.json?.queued === true && r.json?.pending_id > 0, "write is queued, not applied");
  const pendingId = r.json.pending_id;
  const before = await s.tool("list_pages", {});
  assert(!before.json.some((p) => p.title === "待审批页面"), "page not created before approval");
  assert(!fs.existsSync(path.join(WS, "pages", "待审批页面.md")), "no file on disk before approval");
  s.kill();

  // 5) bridge (what the settings UI calls) lists + approves the queued write
  const bridge = spawn(EXE, ["--bridge", String(PORT)], { stdio: ["ignore", "ignore", "inherit"] });
  kids.push(bridge);
  await new Promise((r2) => setTimeout(r2, 2200));
  const list = await post("mcp_pending_list");
  assert(list.some((p) => p.id === pendingId && p.status === "pending"), "queue shows pending write");
  const approved = await post("mcp_pending_approve", { id: pendingId });
  assert(approved.id > 0, "approve executes the queued tool");
  assert(fs.existsSync(path.join(WS, "pages", "待审批页面.md")), "approved write lands on disk");
  const after = await post("mcp_pending_list");
  assert(after.find((p) => p.id === pendingId).status === "approved", "queue entry marked approved");
  let twice = false;
  try {
    await post("mcp_pending_approve", { id: pendingId });
  } catch (e) {
    twice = String(e).includes("已处理");
  }
  assert(twice, "approving twice is refused");

  // 6) reject leaves data untouched
  const s2 = session();
  await s2.rpc("initialize", {});
  const r2 = await s2.tool("create_page", { title: "被拒绝页面" });
  const pid2 = r2.json.pending_id;
  await post("mcp_pending_reject", { id: pid2 });
  const finalList = await post("mcp_pending_list");
  assert(finalList.find((p) => p.id === pid2).status === "rejected", "rejected entry marked rejected");
  assert(!fs.existsSync(path.join(WS, "pages", "被拒绝页面.md")), "rejected write never lands on disk");
  s2.kill();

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