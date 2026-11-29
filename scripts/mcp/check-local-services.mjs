import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { createInterface } from 'node:readline';

const args = process.argv.slice(2);
assert(args.length === 4 && args[0] === '--runtime' && args[2] === '--output');
const runtime = fs.realpathSync(args[1]);
const output = path.resolve(args[3]);
fs.mkdirSync(output, { mode: 0o700 });
const state = path.join(output, 'state');
fs.mkdirSync(state, { mode: 0o700 });
const node = path.join(runtime, process.platform === 'win32' ? 'node.exe' : 'node');
const account = '711539af-2e31-455a-bfb8-e42dab51d7f8';
const pending = new Map();
const responses = new Map();
const calls = [];
const deadlines = new Set();
const services = new Map();
let nextId = 1;
let invalid;
let stderrBytes = 0;
let exited = false;
let cancelledLocal;
let receivedCancelled;
const cancelledRequest = new Promise((resolve) => { receivedCancelled = resolve; });
const flags = ['--experimental-permission', `--allow-fs-read=${runtime}`,
  `--allow-fs-read=${state}`, `--allow-fs-write=${state}`];
const env = process.platform === 'win32'
  ? { SystemRoot: process.env.SystemRoot ?? 'C:\\Windows', PATH: path.dirname(node), TEMP: output, TMP: output }
  : { PATH: '/usr/bin:/bin', TMPDIR: output };
const child = spawn(node, [...flags, path.join(runtime, 'cm-entry.mjs'),
  '--state-dir', state, '--roots-json', '[]'], { env, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
const ended = new Promise((resolve, reject) => {
  child.once('exit', (code) => { exited = true; resolve(code); });
  child.once('error', reject);
});
child.stderr.on('data', (chunk) => { stderrBytes += chunk.length; });
child.stdin.on('error', (error) => { invalid = error; });
const send = (channel, message) => child.stdin.write(`${JSON.stringify({ v: 1, channel, message })}\n`);
const reply = (id, result) => send('local_services', { id, result });

const lines = createInterface({ input: child.stdout });
lines.on('line', (raw) => {
  try {
    assert(Buffer.byteLength(raw) <= 32 * 1024 * 1024);
    const frame = JSON.parse(raw);
    assert.equal(frame.v, 1);
    if (frame.channel === 'local_services') {
      assert(Buffer.byteLength(raw) <= 1024);
      const { id, method, params } = frame.message;
      assert.equal(id, calls.length + 1);
      assert.deepEqual(Object.keys(frame.message).sort(), ['id', 'method', 'params']);
      calls.push({ id, method, params });
      if (method === 'list') reply(id, { services: [...services.values()] });
      else if (method === 'set' && params.port === 9001) {
        cancelledLocal = id;
        receivedCancelled();
      } else if (method === 'set') {
        const host = params.target === 'guest' ? 'localhost' : 'host.cm.localhost';
        const rule = { instanceId: account, ...params, url: `http://${host}:${params.port}` };
        services.set(`${params.target}:${params.port}`, rule);
        reply(id, rule);
      } else {
        assert.equal(method, 'remove');
        services.delete(`${params.target}:${params.port}`);
        reply(id, { removed: true });
      }
    } else {
      assert.equal(frame.channel, 'mcp', 'Management tools must not attach a browser or request filesystem roots');
      if (Object.hasOwn(frame.message, 'id')) {
        responses.set(frame.message.id, frame.message);
        pending.get(frame.message.id)?.(frame.message);
      }
    }
  } catch (error) { invalid = error; }
});

async function bounded(promise, timeout = 15_000) {
  let timer;
  try {
    return await Promise.race([promise, new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error('Owned MCP local-services fixture timed out')), timeout);
      deadlines.add(timer);
    })]);
  } finally { clearTimeout(timer); deadlines.delete(timer); }
}

async function request(method, params) {
  const id = nextId++;
  const response = new Promise((resolve) => pending.set(id, resolve));
  send('mcp', { jsonrpc: '2.0', id, method, params });
  try {
    const value = await bounded(response);
    if (invalid) throw invalid;
    return value;
  } finally { pending.delete(id); }
}

const call = (name, parameters) => request('tools/call', { name, arguments: parameters });
function content(response) {
  assert(response.result);
  assert.equal(response.result.content.length, 1);
  assert.equal(response.result.content[0].type, 'text');
  const parsed = JSON.parse(response.result.content[0].text);
  assert.deepEqual(response.result.structuredContent, parsed);
  return parsed;
}

try {
  const init = await request('initialize', { protocolVersion: '2025-06-18', capabilities: {},
    clientInfo: { name: 'cm-local-services-contract', version: '1' } });
  assert.equal(init.result.serverInfo.version, '1.12.0');
  send('mcp', { jsonrpc: '2.0', method: 'notifications/initialized' });
  const listed = await request('tools/list', {});
  const tools = listed.result.tools;
  assert.equal(tools.length, 35);
  assert.equal(new Set(tools.map((tool) => tool.name)).size, 35);
  for (const [name, required] of [['list_local_services', []],
    ['set_local_service', ['enabled', 'port', 'target']], ['remove_local_service', ['port', 'target']]]) {
    const tool = tools.find((item) => item.name === name);
    assert(tool);
    assert.equal(tool.inputSchema.additionalProperties, false);
    assert.equal(tool.annotations.idempotentHint, name === 'list_local_services');
    assert.deepEqual((tool.inputSchema.required ?? []).sort(), required);
    if (name !== 'list_local_services') {
      assert.deepEqual(tool.inputSchema.properties.target.enum, ['guest', 'host']);
      assert.equal(tool.inputSchema.properties.port.type, 'integer');
      assert.equal(tool.inputSchema.properties.port.minimum, 1);
      assert.equal(tool.inputSchema.properties.port.maximum, 65535);
      assert(tool.description.includes('all local website connections'));
    }
  }
  assert.equal(calls.length, 0);
  assert.deepEqual(content(await call('list_local_services', {})), { services: [] });
  const enabled = content(await call('set_local_service', { target: 'guest', port: 8765, enabled: true }));
  assert.equal(enabled.enabled, true);
  assert.equal(enabled.url, 'http://localhost:8765');
  assert.deepEqual(content(await call('list_local_services', {})).services, [enabled]);
  assert.equal(content(await call('set_local_service', { target: 'guest', port: 8765, enabled: false })).enabled, false);
  assert.deepEqual(content(await call('remove_local_service', { target: 'guest', port: 8765 })), { removed: true });
  const hostRule = content(await call('set_local_service', { target: 'host', port: 8765, enabled: true }));
  assert.equal(hostRule.url, 'http://host.cm.localhost:8765');
  assert.deepEqual(content(await call('list_local_services', {})).services, [hostRule]);
  assert.deepEqual(content(await call('remove_local_service', { target: 'host', port: 8765 })), { removed: true });
  const beforeInvalid = calls.length;
  for (const parameters of [{ target: 'guest', port: 8765, enabled: true, instance: account },
    { target: 'guest', port: 8765, enabled: true, host: '127.0.0.1' },
    { target: 'guest', port: 0, enabled: true }, { target: 'guest', port: 65536, enabled: true },
    { target: 'guest', port: 1.5, enabled: true }, { target: 'guest', port: '8765', enabled: true },
    { target: 'guest', port: 8765, enabled: 'true' }]) {
    const invalidCall = await call('set_local_service', parameters);
    assert.equal(invalidCall.result.isError, true);
    assert.equal(content(invalidCall).code, 'invalid_request');
  }
  assert.equal((await call('list_local_services', { instance: account })).result.isError, true);
  assert.equal((await call('remove_local_service', { target: 'guest', port: 8765, enabled: true })).result.isError, true);
  assert.equal(calls.length, beforeInvalid);
  assert.equal((await call('unknown_cm_tool', {})).error.code, -32602);
  assert.equal((await call('upload_file', { uid: 'fixture', filePaths: ['unshared'] })).error.code, -32602);
  assert.equal((await call('take_screenshot', { filePath: path.join(output, 'outside.png') })).error.code, -32602);
  assert.equal((await call('new_page', { url: 'about:blank', isolatedContext: 'other' })).error.code, -32602);
  const cancelledId = nextId++;
  send('mcp', { jsonrpc: '2.0', id: cancelledId, method: 'tools/call',
    params: { name: 'set_local_service', arguments: { target: 'guest', port: 9001, enabled: true } } });
  await bounded(cancelledRequest);
  send('mcp', { jsonrpc: '2.0', method: 'notifications/cancelled', params: { requestId: cancelledId } });
  await request('ping', {});
  reply(cancelledLocal, { instanceId: account, target: 'guest', port: 9001, enabled: true, url: 'http://localhost:9001' });
  await call('list_local_services', {});
  assert(!responses.has(cancelledId));
  child.stdin.end();
  const exit = await bounded(ended);
  assert.equal(exit, 0);
  if (invalid) throw invalid;
  const hash = (file) => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
  const receipt = { passed: true, backend: 'simulated local-service replies; no real browser or account',
    node: '22.23.4', package: '1.12.0', toolCount: tools.length, retainedOfficialTools: 32,
    strictParameters: true, hostRules: true, cancelledReplySuppressed: true,
    managementCdpRequests: 0, rootRequests: 0, exit, stderrBytes, localServiceRequests: calls.length,
    runtimeManifestSha256: hash(path.join(runtime, 'manifest.json')),
    nodeSha256: hash(node), tools: tools.map((tool) => tool.name) };
  fs.writeFileSync(path.join(output, 'receipt.json'), `${JSON.stringify(receipt, null, 2)}\n`, { flag: 'wx', mode: 0o600 });
  console.log(JSON.stringify(receipt));
} finally {
  for (const timer of deadlines) clearTimeout(timer);
  child.stdin.end();
  if (!exited) {
    try { await bounded(ended, 2000); }
    catch { child.kill('SIGTERM'); await bounded(ended, 2000); }
  }
  lines.close();
}
