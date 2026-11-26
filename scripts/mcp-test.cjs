// P1 real-data test: drive xin.exe --mcp over stdio, verify disk + sqlite + search.
const { spawn } = require("child_process");
const fs = require("fs");
const path = require("path");

const EXE = process.argv[2] || path.join(__dirname, "..", "src-tauri", "target", "debug", "xin.exe");
const WS = process.argv[3] || path.join(process.env.TEMP, "xin-p1-test-ws");
fs.rmSync(WS, { recursive: true, force: true });
// The app refuses to recreate a vanished workspace, so create it before pointing config at it.
fs.mkdirSync(path.join(WS, "pages"), { recursive: true });
fs.mkdirSync(path.join(WS, ".app"), { recursive: true });

const child = spawn(EXE, ["--mcp"], { stdio: ["pipe", "pipe", "inherit"] });
let buf = "";
const pending = new Map();
let nextId = 1;
child.stdout.on("data", (d) => {
  buf += d.toString();
  let i;
  while ((i = buf.indexOf("\n")) >= 0) {
    const line = buf.slice(0, i).trim();
    buf = buf.slice(i + 1);
    if (!line) continue;
    const msg = JSON.parse(line);
    if (msg.id && pending.has(msg.id)) {
      pending.get(msg.id)(msg);
      pending.delete(msg.id);
    }
  }
});
function rpc(method, params) {
  const id = nextId++;
  return new Promise((res, rej) => {
    pending.set(id, res);
    child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
    setTimeout(() => rej(new Error("timeout " + method)), 15000);
  });
}
const tool = async (name, args) => {
  const r = await rpc("tools/call", { name, arguments: args });
  if (r.error) throw new Error(JSON.stringify(r.error));
  const text = r.result.content[0].text;
  if (r.result.isError) throw new Error(text);
  return JSON.parse(text);
};
const assert = (cond, msg) => {
  if (!cond) throw new Error("ASSERT FAIL: " + msg);
  console.log("ok -", msg);
};

(async () => {
  const cfgPath = path.join(process.env.APPDATA, "xin", "config.json");
  const savedCfg = fs.existsSync(cfgPath) ? fs.readFileSync(cfgPath, "utf8") : null;
  const restore = () => {
    try {
      if (savedCfg !== null) fs.writeFileSync(cfgPath, savedCfg);
      else fs.rmSync(cfgPath, { force: true });
    } catch {}
  };
  process.on("exit", restore);
  try {
    await main(cfgPath);
  } finally {
    restore();
  }
})().catch((e) => {
  console.error("TEST FAILED:", e.message);
  try { child.kill(); } catch {}
  process.exit(1);
});

async function main(cfgPath) {
  fs.mkdirSync(path.dirname(cfgPath), { recursive: true });
  fs.writeFileSync(cfgPath, JSON.stringify({ workspace: WS, ai: {} }));
  child.kill();
  await new Promise((r) => setTimeout(r, 300));
  const c2 = spawn(EXE, ["--mcp"], { stdio: ["pipe", "pipe", "inherit"] });
  child.stdout.removeAllListeners();
  // rebind
  buf = "";
  c2.stdout.on("data", (d) => {
    buf += d.toString();
    let i;
    while ((i = buf.indexOf("\n")) >= 0) {
      const line = buf.slice(0, i).trim();
      buf = buf.slice(i + 1);
      if (!line) continue;
      const msg = JSON.parse(line);
      if (msg.id && pending.has(msg.id)) {
        pending.get(msg.id)(msg);
        pending.delete(msg.id);
      }
    }
  });
  const rpc2 = (method, params) => {
    const id = nextId++;
    return new Promise((res, rej) => {
      pending.set(id, res);
      c2.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
      setTimeout(() => rej(new Error("timeout " + method)), 15000);
    });
  };
  const tool2 = async (name, args) => {
    const r = await rpc2("tools/call", { name, arguments: args });
    if (r.error) throw new Error(JSON.stringify(r.error));
    const text = r.result.content[0].text;
    if (r.result.isError) throw new Error(text);
    return JSON.parse(text);
  };

  const init = await rpc2("initialize", { protocolVersion: "2024-11-05", capabilities: {}, clientInfo: { name: "test", version: "0" } });
  assert(init.result.serverInfo.name === "xin", "initialize handshake");
  const tl = await rpc2("tools/list", {});
  const names = tl.result.tools.map((t) => t.name);
  for (const need of ["list_pages", "read_page", "create_page", "update_page", "search", "list_tasks", "create_task", "update_task"]) {
    assert(names.includes(need), "tool exposed: " + need);
  }

  const folder = await tool2("create_page", { title: "临时占位" }); // ensure ws exists
  await tool2("update_page", { id: folder.id, markdown: "# 占位\n" });
  // folder CRUD via create_page folder? folders only via commands; MCP has no folder tool (spec: pages+tasks).
  const p1 = await tool2("create_page", { title: "中文搜索验证", markdown: "# 中文搜索验证\n\n全文搜索应当命中这段独特的句子：紫金山天文台观测记录。\n\n- 待办一\n- [x] 待办二\n" });
  assert(p1.id > 0, "create_page returns id");
  const mdPath = path.join(WS, p1.rel_path);
  assert(fs.existsSync(mdPath), "md mirror on disk: " + p1.rel_path);
  assert(fs.existsSync(mdPath.replace(/\.md$/, ".json")), "json sidecar on disk");
  const mdDisk = fs.readFileSync(mdPath, "utf8");
  assert(mdDisk.includes("# 中文搜索验证") && mdDisk.includes("- [x] 待办二"), "md mirror content correct");
  const side = JSON.parse(fs.readFileSync(mdPath.replace(/\.md$/, ".json"), "utf8"));
  assert(Array.isArray(side) && side[0].type === "heading", "sidecar is BlockNote blocks");

  const read = await tool2("read_page", { id: p1.id });
  assert(read.markdown.includes("紫金山天文台观测记录"), "read_page markdown");
  assert(read.blocks.length === 4, "read_page blocks count = 4");

  const hits = await tool2("search", { query: "紫金山天文台" });
  assert(hits.some((h) => h.id === p1.id), "CJK search hits created page");
  assert(hits[0].snippet.includes("紫金山"), "snippet contains query");

  await tool2("update_page", { id: p1.id, markdown: "# 中文搜索验证\n\n更新后的内容：量子计算笔记。\n" });
  const hits2 = await tool2("search", { query: "量子计算" });
  assert(hits2.some((h) => h.id === p1.id), "search reflects update (incremental index)");
  const hits3 = await tool2("search", { query: "紫金山天文台" });
  assert(!hits3.some((h) => h.id === p1.id), "old text removed from index");

  const list = await tool2("list_pages", {});
  assert(list.length === 2, "list_pages count");

  // sqlite metadata check via disk file presence + size
  assert(fs.existsSync(path.join(WS, ".app", "index.sqlite")), "sqlite metadata file");
  assert(fs.existsSync(path.join(WS, ".app", "search-index")), "tantivy index dir");

  console.log("ALL MCP REAL-DATA TESTS PASSED");
  c2.kill();
  await new Promise((r) => setTimeout(r, 900));
  // config is restored by the caller's finally/exit hook
  for (let i = 0; i < 6; i++) {
    try { fs.rmSync(WS, { recursive: true, force: true }); break; }
    catch { await new Promise((r) => setTimeout(r, 500)); }
  }
  process.exit(0);
}