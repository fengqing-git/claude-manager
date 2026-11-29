import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';

const args = process.argv.slice(2);
assert(args[0] === '--runtime' && args[1] && args.length <= 3);
assert(args.length === 2 || args[2] === '--probe-attach');
const runtime = fs.realpathSync(args[1]);
const node = path.join(runtime, process.platform === 'win32' ? 'node.exe' : 'node');
const temporary = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'cm-devtools-contract-')));
const state = path.join(temporary, 'state');
fs.mkdirSync(state, { mode: 0o700 });
const windows = process.platform === 'win32';
const environment = windows
  ? { SystemRoot: process.env.SystemRoot ?? 'C:\\Windows',
      PATH: `${path.dirname(node)};C:\\Windows\\System32`, TEMP: temporary, TMP: temporary }
  : { PATH: '/usr/bin:/bin', TMPDIR: temporary };
const flags = ['--experimental-permission', `--allow-fs-read=${runtime}`,
  `--allow-fs-read=${state}`, `--allow-fs-write=${state}`];
const child = spawn(node, [...flags, path.join(runtime, 'cm-entry.mjs'),
  '--state-dir', windows ? `\\\\?\\${state}` : state, '--roots-json', '[]'], {
  env: environment, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true,
});
const waiting = new Map();
const cdp = [];
let stderr = 0;
let invalid;
let cdpWaiter;
child.stderr.on('data', (chunk) => { stderr += chunk.length; });
child.stdin.on('error', (error) => { invalid = error; });
const lines = createInterface({ input: child.stdout });
lines.on('line', (raw) => {
  try {
    assert(Buffer.byteLength(raw) <= 32 * 1024 * 1024);
    const frame = JSON.parse(raw);
    assert.equal(frame.v, 1);
    assert(frame.message && typeof frame.message === 'object' && !Array.isArray(frame.message));
    if (frame.channel === 'cdp') {
      cdp.push(frame.message);
      cdpWaiter?.(frame.message);
    } else {
      assert.equal(frame.channel, 'mcp');
      if (Object.hasOwn(frame.message, 'id')) waiting.get(frame.message.id)?.(frame.message);
    }
  } catch (error) { invalid = error; }
});
const ended = new Promise((resolve, reject) => {
  child.once('exit', (code) => resolve(code));
  child.once('error', reject);
});
const deadlines = new Set();
async function bounded(promise) {
  let deadline;
  try {
    return await Promise.race([promise, new Promise((_, reject) => {
      deadline = setTimeout(() => reject(new Error('Owned Node fixture timed out')), 15_000);
      deadlines.add(deadline);
    })]);
  } finally { clearTimeout(deadline); deadlines.delete(deadline); }
}
function send(message) {
  child.stdin.write(`${JSON.stringify({ v: 1, channel: 'mcp', message })}\n`);
}
async function request(message) {
  const response = new Promise((resolve) => waiting.set(message.id, resolve));
  send(message);
  try { return await bounded(response); }
  finally { waiting.delete(message.id); }
}

try {
  const initialized = await request({ jsonrpc: '2.0', id: 1, method: 'initialize', params: {
    protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'cm-fixture', version: '1' },
  } });
  assert(initialized.result && !initialized.error);
  send({ jsonrpc: '2.0', method: 'notifications/initialized' });
  const listing = await request({ jsonrpc: '2.0', id: 2, method: 'tools/list' });
  assert(listing.result.tools.some((tool) => tool.name === 'list_pages'));
  assert.equal(cdp.length, 0);
  const upload = await request({ jsonrpc: '2.0', id: 3, method: 'tools/call', params: {
    name: 'upload_file', arguments: { uid: 'fixture', filePaths: ['unshared-fixture'] },
  } });
  assert.equal(upload.error?.message, 'File uploads are unavailable for managed browsers.');
  const outside = await request({ jsonrpc: '2.0', id: 4, method: 'tools/call', params: {
    name: 'take_screenshot', arguments: { filePath: path.join(temporary, 'outside.png') },
  } });
  assert.equal(outside.error?.code, -32602);
  const isolated = await request({ jsonrpc: '2.0', id: 5, method: 'tools/call', params: {
    name: 'new_page', arguments: { url: 'about:blank', isolatedContext: 'other-context' },
  } });
  assert.equal(isolated.error?.code, -32602);
  assert.equal(isolated.error?.message, 'Managed DevTools uses the current account browser profile; omit isolatedContext.');
  assert.equal(cdp.length, 0);
  let firstCdp = null;
  if (args[2] === '--probe-attach') {
    const frame = new Promise((resolve) => { cdpWaiter = resolve; });
    send({ jsonrpc: '2.0', id: 6, method: 'tools/call', params: { name: 'list_pages', arguments: {} } });
    firstCdp = (await bounded(frame)).method;
  }
  child.stdin.end();
  assert.equal(await bounded(ended), 0);
  assert.equal(invalid, undefined);
  assert(!fs.existsSync(path.join(temporary, 'outside.png')));
  const bytes = fs.readFileSync(path.join(runtime, 'manifest.json'));
  console.log(JSON.stringify({ passed: true, platform: process.platform,
    permission_flags: flags.map((flag) => flag.split('=')[0]),
    initialize_passed: true, tools: listing.result.tools.length,
    initialize_and_list_cdp_frames: 0, upload_refused_before_cdp: true,
    isolated_context_refused_before_cdp: true,
    outside_write_refused_before_cdp: true, first_attach_cdp_method: firstCdp,
    cdp_responses_sent: 0, browser_launched: false, eof_exit_code: 0,
    runtime_manifest_sha256: createHash('sha256').update(bytes).digest('hex'),
    stderr_bytes: stderr,
  }));
} finally {
  for (const deadline of deadlines) clearTimeout(deadline);
  lines.close();
  if (child.exitCode === null) {
    child.kill();
    await ended;
  }
  fs.rmSync(temporary, { recursive: true });
}
