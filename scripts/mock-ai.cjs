// Local mock OpenAI-compatible provider for P1 UI verification (SSE + non-stream).
const http = require("http");
const reply = (q) => {
  if (q.includes('长回答')) return '这是一段很长的回复，用于验证流式中断。'.repeat(60);
  if (q.includes("总结")) return "要点一：验证了存储落盘。\n要点二：验证了全文搜索。\n要点三：验证了流式回复。";
  if (q.includes("整理")) return "# 整理后标题\n\n- 甲项\n- 乙项\n";
  if (q.includes("续写")) return "续写段落：晨光落在山脊上，观测记录翻开新的一页。\n";
  return "模拟回答：收到「" + q.slice(0, 40) + "」。这是本地 mock provider 的流式回复。";
};
const srv = http.createServer((req, res) => {
  if (req.url.endsWith('/models')) {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ data: [{ id: 'mock-a' }, { id: 'mock-b' }, { id: 'deepseek-chat' }] }));
    return;
  }
  let body = "";
  req.on("data", (d) => (body += d));
  req.on("end", () => {
    let j = {};
    try { j = JSON.parse(body); } catch {}
    const msgs = j.messages || [];
    const q = (msgs[msgs.length - 1] || {}).content || "";
    const text = reply(q);
    console.log("REQ", req.url, "stream=" + !!j.stream, "q=" + q.slice(0, 30));
    if (j.stream) {
      res.writeHead(200, { "Content-Type": "text/event-stream", "Cache-Control": "no-cache" });
      const chunks = text.match(/.{1,6}/gs) || [];
      let i = 0;
      const t = setInterval(() => {
        if (i >= chunks.length) {
          res.write("data: [DONE]\n\n");
          res.end();
          clearInterval(t);
          return;
        }
        res.write("data: " + JSON.stringify({ choices: [{ delta: { content: chunks[i] } }] }) + "\n\n");
        i++;
      }, 25);
    } else {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ choices: [{ message: { content: text } }] }));
    }
  });
});
srv.listen(8787, "127.0.0.1", () => console.log("mock ai on 8787"));