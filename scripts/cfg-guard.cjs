// Shared helper: restore config safely (never propagate a dangling workspace).
const fs = require("fs");
const path = require("path");
function safeSaveCfg() {
  const p = path.join(process.env.APPDATA, "xin", "config.json");
  let raw = null;
  try {
    raw = fs.existsSync(p) ? fs.readFileSync(p, "utf8") : null;
  } catch {}
  if (raw) {
    try {
      const j = JSON.parse(raw);
      const ws = j.workspace;
      if (typeof ws === "string" && ws && !fs.existsSync(ws)) raw = null; // dangling → drop
    } catch {
      raw = null;
    }
  }
  return { path: p, raw };
}
module.exports = { safeSaveCfg };
