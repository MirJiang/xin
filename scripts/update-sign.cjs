// Build/sign a xin update manifest.
// Usage:
//   node scripts\update-sign.cjs --key update-key.json --zip dist\xin-0.2.0.zip --url https://... --version 0.2.0 [--notes "..." | --notes-file notes.txt] [--out manifest.json]
//
// Payload (must match src-tauri/src/update.rs):
//   xin-update-v1\n{version}\n{sha256}\n{size}\n{url}
const crypto = require("crypto");
const fs = require("fs");
const path = require("path");

const args = {};
for (let i = 2; i < process.argv.length; i += 2) {
  const k = process.argv[i].replace(/^--/, "");
  args[k] = process.argv[i + 1];
}
for (const k of ["key", "version", "url"]) {
  if (!args[k]) {
    console.error(`missing --${k}`);
    process.exit(1);
  }
}
const zipPath = args.zip;
const keyFile = path.resolve(args.key);
const key = JSON.parse(fs.readFileSync(keyFile, "utf8"));
const privateKey = crypto.createPrivateKey({ key: key.privateKeyJwk, format: "jwk" });

let size = Number(args.size || 0);
let sha256 = args.sha256 || "";
if (zipPath) {
  const buf = fs.readFileSync(path.resolve(zipPath));
  size = buf.length;
  sha256 = crypto.createHash("sha256").update(buf).digest("hex");
}
if (!size || !/^[0-9a-f]{64}$/i.test(sha256)) {
  console.error("need --zip or valid --size/--sha256");
  process.exit(1);
}
const payload = `xin-update-v1\n${args.version}\n${sha256.toLowerCase()}\n${size}\n${args.url}`;
const signature = crypto.sign(null, Buffer.from(payload, "utf8"), privateKey).toString("base64");

// 更新说明：CI 把上一个 tag 到这次的提交标题写成文件传进来（更新弹窗里展示）。
// 也兼容直接 --notes "..." 传一段文本。
let notes = args.notes || "";
if (args["notes-file"]) {
  try {
    notes = fs.readFileSync(path.resolve(args["notes-file"]), "utf8").trim();
  } catch (e) {
    console.error(`cannot read --notes-file: ${e.message}`);
    process.exit(1);
  }
}

const manifest = {
  version: args.version,
  notes,
  url: args.url,
  sha256: sha256.toLowerCase(),
  size,
  signature,
};
const text = JSON.stringify(manifest, null, 2);
if (args.out) fs.writeFileSync(path.resolve(args.out), text);
console.log(text);
