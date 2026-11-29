import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import path from "node:path";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../../..");
const desktop = createRequire(path.join(root, "apps/desktop/package.json"));
const vite = createRequire(desktop.resolve("vite"));
const { minifySync } = await import(vite.resolve("rolldown/utils"));
let size = 0;
const chunks = [];
for await (const chunk of process.stdin) {
  size += chunk.length;
  if (size > 65536) throw Error("Probe source exceeds its bound");
  chunks.push(chunk);
}
const input = Buffer.concat(chunks).toString("utf8");
if (!input || input.includes("\0")) throw Error("Invalid probe source");
const result = minifySync("owned-fingerprint-probe.js", input, {
  compress: false,
  mangle: false,
});
if (result.errors.length || !result.code || Buffer.byteLength(result.code) > 65536) {
  throw Error("Probe source compaction failed");
}
process.stdout.write(result.code.replace(/;\s*$/, ""));
