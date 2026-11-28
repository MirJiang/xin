// P2 verification: MCP task tools against a real temp workspace.
const { spawn } = require("child_process");
const fs = require("fs");
const path = require("path");

const EXE = process.argv[2] || path.join(__dirname, "..", "src-tauri", "target", "debug", "xin-mcp.exe");
const WS = path.join(process.env.TEMP, "xin-p2-ws");
fs.rmSync(WS, { recursive: true, force: true });
// The app refuses to recreate a vanished workspace, so create it before pointing config at it.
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
// Always restore the user's config, including on assertion failure.
process.on("exit", restore);
fs.mkdirSync(path.dirname(cfgPath), { recursive: true });
fs.writeFileSync(cfgPath, JSON.stringify({ workspace: WS, mcp: { enabled: true, policy: "all", tools: {} } }));

const child = spawn(EXE, ["--mcp"], { stdio: ["pipe", "pipe", "inherit"] });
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
    if (m.id && pend.has(m.id)) { pend.get(m.id)(m); pend.delete(m.id); }
  }
});
const rpc = (method, params) => new Promise((res, rej) => {
  const id = nid++;
  pend.set(id, res);
  child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
  setTimeout(() => rej(new Error("timeout " + method)), 20000);
});
const tool = async (name, args) => {
  const r = await rpc("tools/call", { name, arguments: args });
  if (r.error) throw new Error(JSON.stringify(r.error));
  const t = r.result.content[0].text;
  if (r.result.isError) throw new Error(t);
  return JSON.parse(t);
};
const assert = (c, m) => { if (!c) throw new Error("ASSERT FAIL: " + m); console.log("ok -", m); };

(async () => {
  await rpc("initialize", {});
  const tl = await rpc("tools/list", {});
  const names = tl.result.tools.map((t) => t.name);
  assert(names.includes("list_tasks") && names.includes("create_task") && names.includes("update_task"), "task tools exposed: " + names.join(","));

  const dbs = await tool("db_list", {});
  assert(dbs.length === 1 && dbs[0].name === "任务", "default 任务 database auto-created");
  const fields = dbs[0].fields.map((f) => f.name);
  assert(fields.includes("名称") && fields.includes("状态"), "default fields: " + fields.join(","));

  const t1 = await tool("create_task", { fields: { 名称: "写 P2 报告", 状态: "doing", 优先级: "p0", 负责人: "lead" } });
  assert(t1.id > 0 && t1.data[String(dbs[0].fields[0].id)] === "写 P2 报告", "create_task resolves field names → ids");
  const t2 = await tool("create_task", { fields: { 名称: "评审 UI", 状态: "todo" } });
  assert(t2.id !== t1.id, "second task created");

  const all = await tool("list_tasks", {});
  assert(all.rows.length === 2, "list_tasks returns 2 rows");
  const doing = await tool("list_tasks", { status: "doing" });
  assert(doing.rows.length === 1 && doing.rows[0].id === t1.id, "list_tasks status filter");

  const upd = await tool("update_task", { row_id: t1.id, fields: { 状态: "done", 已完成: true } });
  const statusField = dbs[0].fields.find((f) => f.name === "状态");
  assert(upd.data[String(statusField.id)] === "done", "update_task patches status");
  const stillTitle = upd.data[String(dbs[0].fields[0].id)];
  assert(stillTitle === "写 P2 报告", "update_task keeps untouched fields (partial patch)");

  await tool("delete_task", { row_id: t2.id });
  const after = await tool("list_tasks", {});
  assert(after.rows.length === 1, "delete_task removes row");

  assert(fs.existsSync(path.join(WS, ".app", "index.sqlite")), "sqlite holds db rows");

  // Behavior: a vanished workspace must be reported, never silently swapped for another one.
  child.kill();
  await new Promise((r) => setTimeout(r, 700));
  const gonePath = path.join(process.env.TEMP, "xin-gone-ws-" + Date.now());
  fs.writeFileSync(cfgPath, JSON.stringify({ workspace: gonePath }));
  const c3 = spawn(EXE, ["--mcp"], { stdio: ["pipe", "pipe", "inherit"] });
  let buf3 = "";
  const pend3 = new Map();
  let nid3 = 1;
  c3.stdout.on("data", (d) => {
    buf3 += d;
    let i;
    while ((i = buf3.indexOf("\n")) >= 0) {
      const l = buf3.slice(0, i).trim();
      buf3 = buf3.slice(i + 1);
      if (!l) continue;
      const m = JSON.parse(l);
      if (m.id && pend3.has(m.id)) { pend3.get(m.id)(m); pend3.delete(m.id); }
    }
  });
  const rpc3 = (method, params) => new Promise((res) => {
    const id = nid3++;
    pend3.set(id, res);
    c3.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
  });
  await rpc3("initialize", {});
  const bad = await rpc3("tools/call", { name: "list_tasks", arguments: {} });
  const badText = bad.result.content[0].text;
  assert(bad.result.isError === true && badText.includes("workspace not found"), "missing workspace reported, not silently swapped: " + badText.slice(0, 80));
  assert(!fs.existsSync(gonePath), "missing workspace path was not recreated");
  c3.kill();
  await new Promise((r) => setTimeout(r, 500));

  console.log("ALL P2 MCP TASK TESTS PASSED");
  child.kill();
  await new Promise((r) => setTimeout(r, 800));
  if (saved !== null) fs.writeFileSync(cfgPath, saved); else fs.rmSync(cfgPath, { force: true });
  for (let i = 0; i < 6; i++) {
    try { fs.rmSync(WS, { recursive: true, force: true }); break; } catch { await new Promise((r) => setTimeout(r, 400)); }
  }
  process.exit(0);
})().catch((e) => { console.error("TEST FAILED:", e.message); try { child.kill(); } catch {} process.exit(1); });
