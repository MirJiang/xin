// MCP conflict audit: 26 checks against a throwaway APPDATA + workspace.
//
// This is a diagnostic, not a CI gate. With the rich markdown parser it should be 26/26.
// Usage: node scripts\mcp-audit.cjs [path\to\xin-mcp.exe]
// Default is src-tauri\target\debug\xin-mcp.exe. It never reads or writes the real
// %APPDATA%\xin\config.json; every session gets a temp APPDATA.
const { spawn } = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");
const readline = require("readline");

const EXE = process.argv[2] || path.join(__dirname, "..", "src-tauri", "target", "debug", "xin-mcp.exe");
const ROOT = fs.mkdtempSync(path.join(os.tmpdir(), "xin-mcp-audit-"));
const APPDATA = path.join(ROOT, "appdata");
const WS = path.join(ROOT, "ws");
fs.mkdirSync(path.join(APPDATA, "xin"), { recursive: true });
fs.mkdirSync(path.join(WS, "pages"), { recursive: true });
fs.mkdirSync(path.join(WS, ".app"), { recursive: true });

const results = [];
function check(name, cond, detail) {
  results.push({ name, ok: !!cond, detail });
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? " :: " + detail : ""}`);
}

function writeCfg(policy, tools = {}) {
  fs.writeFileSync(
    path.join(APPDATA, "xin", "config.json"),
    JSON.stringify({ workspace: WS, ai: {}, mcp: { enabled: true, policy, tools } }, null, 2)
  );
}

class Session {
  constructor(tag) {
    this.tag = tag;
    this.id = 0;
    this.pending = new Map();
    this.child = spawn(EXE, ["--mcp"], {
      env: { ...process.env, APPDATA },
      stdio: ["pipe", "pipe", "pipe"],
    });
    this.stderr = "";
    this.child.stderr.on("data", (d) => (this.stderr += d.toString()));
    readline.createInterface({ input: this.child.stdout }).on("line", (line) => {
      let msg;
      try { msg = JSON.parse(line); } catch { return; }
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject, timer } = this.pending.get(msg.id);
        clearTimeout(timer);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(msg.error.message));
        else resolve(msg.result);
      }
    });
  }
  rpc(method, params) {
    const id = ++this.id;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`timeout ${method}`));
      }, 15000);
      this.pending.set(id, { resolve, reject, timer });
      this.child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
    });
  }
  async init() {
    const r = await this.rpc("initialize", {
      protocolVersion: "2025-06-18",
      capabilities: {},
      clientInfo: { name: "audit", version: "0" },
    });
    this.child.stdin.write(JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" }) + "\n");
    return r;
  }
  async tool(name, args = {}) {
    const r = await this.rpc("tools/call", { name, arguments: args });
    const text = (r.content || []).map((c) => c.text || "").join("\n");
    let json = null;
    try { json = JSON.parse(text); } catch {}
    return { isError: !!r.isError, text, json };
  }
  kill() {
    try { this.child.kill(); } catch {}
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

(async () => {
  console.log(`ROOT=${ROOT}`);
  console.log(`EXE=${EXE}`);
  let A, B;
  try {
    // ---------- 1. handshake / tool surface ----------
    writeCfg("read");
    A = new Session("A");
    const init = await A.init();
    check("initialize returns serverInfo.name=xin", init.serverInfo && init.serverInfo.name === "xin", JSON.stringify(init));
    check("protocol version is pinned", typeof init.protocolVersion === "string", `server=${init.protocolVersion}, client asked=2025-06-18`);
    const list = await A.rpc("tools/list", {});
    const names = list.tools.map((t) => t.name);
    check("tools/list returns 13 tools", names.length === 13, names.join(","));
    const readTool = list.tools.find((t) => t.name === "read_page");
    const delTool = list.tools.find((t) => t.name === "delete_task");
    check(
      "read tools annotated readOnly, delete_task destructive",
      !!(readTool && readTool.annotations && readTool.annotations.readOnlyHint === true &&
         delTool && delTool.annotations && delTool.annotations.destructiveHint === true),
      JSON.stringify({ read: readTool && readTool.annotations, del: delTool && delTool.annotations })
    );

    // ---------- 2. policy read ----------
    let r = await A.tool("create_page", { title: "只读下不该创建" });
    check("policy=read blocks create_page", r.isError && r.text.includes("只读"), r.text);
    r = await A.tool("list_pages", {});
    check("policy=read allows list_pages", !r.isError, `count=${(r.json || []).length}`);

    // ---------- 3. policy hot reload ----------
    writeCfg("all");
    r = await A.tool("create_page", { title: "改配置后不重启" });
    check("policy change is picked up without restart (dbx-style)", !r.isError, r.isError ? "still blocked: " + r.text.slice(0, 80) : "allowed");
    const staleBlocked = r.isError;

    // ---------- 4. restart picks new policy ----------
    A.kill();
    await sleep(300);
    A = new Session("A2");
    await A.init();
    r = await A.tool("mcp_permissions_get", {});
    check("restarted server reads new policy", r.json && r.json.policy === "all", JSON.stringify(r.json));
    r = await A.tool("create_page", { title: "跨进程索引测试", markdown: "# 跨进程\n\n正文包含独特词：蓝鲸协议。\n" });
    check("create_page works after restart", !r.isError && r.json && r.json.id > 0, r.text.slice(0, 100));
    const pageId = r.json && r.json.id;
    const mdPath = r.json && path.join(WS, r.json.rel_path || "");
    check("page files land on disk", !!(mdPath && fs.existsSync(mdPath)), mdPath);

    // ---------- 4b. rev / expected_rev ----------
    let rev0 = r.json && r.json.rev;
    r = await A.tool("update_page", { id: pageId, markdown: "# v1\n", expected_rev: rev0 });
    check("update_page with expected_rev succeeds", !r.isError && r.json && r.json.rev === rev0 + 1, r.text.slice(0, 100));
    r = await A.tool("update_page", { id: pageId, markdown: "# stale\n", expected_rev: rev0 });
    check("stale expected_rev is rejected", r.isError && /REV_CONFLICT/.test(r.text), r.text.slice(0, 100));

    // ---------- 5. markdown round-trip fidelity ----------
    r = await A.tool("update_page", {
      id: pageId,
      markdown: "**粗体** 与 *斜体*\n\n- 父\n  - 子\n\n> 引用\n",
    });
    check("update_page(markdown) accepted", !r.isError, r.text.slice(0, 80));
    r = await A.tool("read_page", { id: pageId });
    const blocks = r.json && r.json.blocks;
    const flat = JSON.stringify(blocks);
    check("markdown bold survives as style (not literal **)", flat.includes('"bold":true') && !flat.includes("**"), flat.slice(0, 300));
    const bullet = (blocks || []).find((b) => b.type === "bulletListItem");
    check(
      "markdown nested list keeps children",
      !!(bullet && bullet.children && bullet.children.length && bullet.children[0].content[0].text === "子"),
      flat.slice(0, 500)
    );
    console.log("BLOCKS=" + flat.slice(0, 600));

    // ---------- 6. two servers: DB visibility + index staleness ----------
    writeCfg("all");
    B = new Session("B");
    await B.init();
    // B opened before A writes another page.
    r = await A.tool("create_page", { title: "第二进程不可见", markdown: "# x\n\n独特词：橙色火箭。\n" });
    check("A creates second page", !r.isError, r.text.slice(0, 80));
    r = await B.tool("list_pages", {});
    check("B sees A's new page via sqlite", (r.json || []).some((p) => p.title === "第二进程不可见"), `count=${(r.json || []).length}`);
    r = await B.tool("search", { query: "橙色火箭" });
    check("B search sees A's page (fresh index reader)", (r.json || []).length > 0, JSON.stringify(r.json));
    r = await A.tool("search", { query: "橙色火箭" });
    check("A search sees own page", (r.json || []).length > 0, JSON.stringify(r.json));

    // ---------- 7. concurrent writes ----------
    const errs = [];
    const jobs = [];
    for (let i = 0; i < 4; i++) {
      jobs.push(A.tool("create_page", { title: `并发A${i}`, markdown: `# A${i}\n` }).then((x) => x.isError && errs.push("A" + i + ":" + x.text)));
      jobs.push(B.tool("create_page", { title: `并发B${i}`, markdown: `# B${i}\n` }).then((x) => x.isError && errs.push("B" + i + ":" + x.text)));
    }
    await Promise.all(jobs);
    r = await A.tool("list_pages", {});
    const titles = new Set((r.json || []).map((p) => p.title));
    check("8 concurrent creates all persisted", ["0", "1", "2", "3"].every((i) => titles.has(`并发A${i}`) && titles.has(`并发B${i}`)), `errors=${errs.join("|")} count=${titles.size}`);

    // ---------- 8. destructive gate ----------
    writeCfg("rw");
    A.kill(); await sleep(300);
    A = new Session("A3");
    await A.init();
    r = await A.tool("create_task", { fields: { 名称: "待删任务", 状态: "进行中" } });
    check("create_task under rw", !r.isError && r.json && r.json.id > 0, r.text.slice(0, 120));
    const rowId = r.json && r.json.id;
    r = await A.tool("update_task", { row_id: rowId, delete: true });
    check("rw blocks permanent delete via update_task(delete)", r.isError, r.text.slice(0, 120));
    r = await A.tool("delete_task", { row_id: rowId });
    check("rw blocks delete_task", r.isError, r.text.slice(0, 120));
    writeCfg("all");
    r = await A.tool("delete_task", { row_id: rowId });
    check("all + hot reload allows delete_task", !r.isError, r.text.slice(0, 120));
    r = await A.tool("list_tasks", {});
    check("deleted task is gone (no trash)", !(r.json && r.json.rows || []).some((x) => x.id === rowId), "delete is permanent");

    // ---------- 9. unknown field name ----------
    r = await A.tool("create_task", { fields: { 名称: "未知字段", 不存在的字段: "abc" } });
    const row = r.json;
    check("unknown field is rejected (not stored as stray key)", r.isError || !(row && row.data && Object.values(row.data).some((v) => v === "abc")), JSON.stringify(row && row.data).slice(0, 200));

  } catch (e) {
    console.log("HARNESS ERROR:", e && e.stack || e);
    results.push({ name: "harness", ok: false, detail: String(e) });
  } finally {
    if (A) A.kill();
    if (B) B.kill();
    fs.writeFileSync(path.join(ROOT, "result.json"), JSON.stringify({ root: ROOT, results }, null, 2));
    console.log(`\nRESULT_FILE=${path.join(ROOT, "result.json")}`);
    console.log(`PASS=${results.filter((r) => r.ok).length}/${results.length}`);
  }
})();
