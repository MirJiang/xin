// Generate an Ed25519 key pair for xin's signed update manifest.
// Usage: node scripts\update-keygen.cjs [--out update-key.json]
//
// Prints the public key as base64 (pass as XIN_UPDATE_PUBKEY when building).
// The private key file must stay out of the repository / release artifacts.
const crypto = require("crypto");
const fs = require("fs");
const path = require("path");

const outIdx = process.argv.indexOf("--out");
const out = outIdx >= 0 ? process.argv[outIdx + 1] : path.join(__dirname, "..", "update-key.json");
const { publicKey, privateKey } = crypto.generateKeyPairSync("ed25519");
const pubJwk = publicKey.export({ format: "jwk" });
const privJwk = privateKey.export({ format: "jwk" });
const pubB64 = Buffer.from(pubJwk.x, "base64url").toString("base64");

fs.writeFileSync(
  out,
  JSON.stringify({ publicKey: pubB64, privateKeyJwk: privJwk, createdAt: new Date().toISOString() }, null, 2)
);
console.log(`private key file: ${out} (keep secret)`);
console.log(`XIN_UPDATE_PUBKEY=${pubB64}`);
