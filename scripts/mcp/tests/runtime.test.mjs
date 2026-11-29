import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import { EventEmitter, once } from 'node:events';
import dgram from 'node:dgram';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { PassThrough } from 'node:stream';
import { promisify } from 'node:util';
import { pathToFileURL } from 'node:url';
import test from 'node:test';
import { isManagedTargetUrl, ManagedBrowser } from '../runtime/cm-browser-manager.mjs';
import { hostPath, trustedArguments } from '../runtime/cm-files.mjs';
import { Multiplexer } from '../runtime/cm-transport.mjs';

const turn = () => new Promise((resolve) => setImmediate(resolve));

const fileCall = (sourcePath) => ({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: {
  name: 'evaluate_script', arguments: { sourcePath },
} });
const rootIdentity = (root) => {
  const info = fs.lstatSync(root, { bigint: true });
  assert(info.isDirectory() && !info.isSymbolicLink());
  assert.equal(fs.realpathSync(root), root);
  return `${info.dev}:${info.ino}:${info.birthtimeNs}`;
};

async function withFiles(run) {
  const previous = process.cwd();
  const oldTemp = Object.fromEntries(['TMPDIR', 'TEMP', 'TMP'].map((name) => [name, process.env[name]]));
  const temp = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'cm-devtools-roots-')));
  const state = path.join(temp, 'state');
  const root = path.join(temp, 'shared');
  fs.mkdirSync(state, { mode: 0o700 });
  fs.mkdirSync(root);
  try {
    const access = trustedArguments(['--state-dir', state, '--roots-json', JSON.stringify([root])]);
    await run({ temp, state, root, access });
  } finally {
    process.chdir(previous);
    for (const [name, value] of Object.entries(oldTemp)) {
      if (value === undefined) delete process.env[name]; else process.env[name] = value;
    }
    fs.rmSync(temp, { recursive: true });
  }
}

async function rootsTransport(t) {
  const input = new PassThrough();
  const output = new PassThrough();
  const frames = [];
  const exit = [];
  output.on('data', (chunk) => frames.push(JSON.parse(chunk)));
  const mux = new Multiplexer(input, output);
  t.after(() => mux.stop());
  mux.onend = (code) => exit.push(code);
  await mux.mcp.start();
  const reply = (message) => input.write(`${JSON.stringify({ v: 1, channel: 'roots', message })}\n`);
  return { input, output, frames, exit, mux, reply };
}

test('managed target URLs retain blank pages and omit unsupported internal targets', () => {
  const allowed = ['', 'http://fixture.invalid/', 'https://fixture.invalid/a',
    'data:text/plain,fixture', 'blob:https://fixture.invalid/nonce',
    'blob:http://fixture.invalid/nonce', 'blob:null/nonce',
    'blob:null/nonce#fragment', 'blob:HTTPS://fixture.invalid/nonce?fixture=1#fragment', 'about:blank',
    'about:blank/', 'about:blank?fixture=1', 'about:blank#nonce', 'ABOUT:blank'];
  const denied = [undefined, null, 1, {}, '/relative', 'garbage', 'chrome://newtab/',
    'chrome://new-tab-page/', 'chrome://inspect/#devices', 'chrome://settings/',
    'chrome-untrusted://new-tab-page/', 'chrome-extension://fixture/page.html',
    'devtools://devtools/bundled/devtools_app.html', 'file:///fixture.txt',
    'view-source:https://fixture.invalid/', 'filesystem:https://fixture.invalid/temporary/a',
    'ftp://fixture.invalid/', 'ws://fixture.invalid/', 'wss://fixture.invalid/',
    'javascript:void(0)', 'about:srcdoc', 'about:blankx', 'about:BLANK', 'about://host/blank',
    'blob:chrome-extension://fixture/worker', 'blob:chrome://settings/worker', 'blob:file:///worker',
    'blob:blob:https://fixture.invalid/worker', 'blob:http://[', 'blob:null/', 'blob:null/#fragment',
    'blob:data:worker', 'blob:', 'blob:javascript:worker'];
  for (const value of allowed) assert.equal(isManagedTargetUrl(value), true);
  for (const value of denied) assert.equal(isManagedTargetUrl(value), false);
});

test('guest drive paths and Windows verbatim paths preserve component boundaries', () => {
  assert.equal(hostPath('/mnt/cm-host/d/Shared/Project/source.js', true), 'D:\\Shared\\Project\\source.js');
  assert.equal(hostPath('\\\\?\\D:\\Shared\\Project', true), 'D:\\Shared\\Project');
  assert.equal(hostPath('d:\\Shared\\Project', true), 'D:\\Shared\\Project');
  for (const value of ['/mnt/cm-host/d/../secret', '/mnt/cm-host/d/Shared/file:stream',
    '\\\\?\\UNC\\server\\share', '\\\\server\\share', '\\\\.\\pipe\\arbitrary',
    'D:\\Shared\\..\\Private', 'D:\\Shared.\\Private', 'D:\\Shared\\NUL.txt']) {
    assert.throws(() => hostPath(value, true));
  }
});

test('host URL/socket/process entry points fail while an owned loopback control stays reachable', async () => {
  let connections = 0;
  let datagrams = 0;
  const server = http.createServer((_request, response) => response.end('fixture'));
  const udp = dgram.createSocket('udp4');
  const sender = dgram.createSocket('udp4');
  udp.on('message', () => { datagrams += 1; });
  server.on('connection', () => { connections += 1; });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  await new Promise((resolve) => udp.bind(0, '127.0.0.1', resolve));
  const url = `http://127.0.0.1:${server.address().port}/fixture`;
  try {
    await new Promise((resolve, reject) => {
      http.get(url, { agent: false }, (response) => {
        response.resume();
        response.once('end', resolve);
      }).once('error', reject);
    });
    assert.equal(connections, 1);
    connections = 0;
    const datagram = new Promise((resolve) => udp.once('message', resolve));
    sender.send('owned-control', udp.address().port, '127.0.0.1');
    await datagram;
    assert.equal(datagrams, 1);
    datagrams = 0;
    const guard = pathToFileURL(path.resolve(import.meta.dirname, '../runtime/cm-network-guard.mjs')).href;
    const script = `
      import { request } from 'node:http';
      import https from 'node:https';
      import { connect as connectHttp2 } from 'node:http2';
      import dns from 'node:dns';
      import net from 'node:net';
      import tls from 'node:tls';
      import dgram from 'node:dgram';
      import { spawn } from 'node:child_process';
      import { blockHostNetwork } from ${JSON.stringify(guard)};
      const resolver = new dns.Resolver();
      const asyncResolver = new dns.promises.Resolver();
      for (const item of [resolver, asyncResolver]) item.setServers(['127.0.0.1:${udp.address().port}']);
      blockHostNetwork();
      const attempts = [() => fetch(${JSON.stringify(url)}), () => request(${JSON.stringify(url)}),
        () => https.get('https://127.0.0.1:${server.address().port}/'),
        () => net.connect({port:${server.address().port},host:'127.0.0.1'}),
        () => new net.Socket().connect(${server.address().port},'127.0.0.1'),
        () => tls.connect({port:${server.address().port},host:'127.0.0.1'}),
        () => dgram.createSocket('udp4'), () => new WebSocket('ws://127.0.0.1:${server.address().port}'),
        () => spawn('untrusted-browser'), () => request(${JSON.stringify(url)}, {method:'CONNECT'}),
        () => connectHttp2(${JSON.stringify(url)}), () => dns.lookup('127.0.0.1', () => {}),
        () => dns.promises.lookup('127.0.0.1'),
        () => resolver.resolve4('fixture.invalid', () => {}), () => asyncResolver.resolve4('fixture.invalid')];
      let blocked = 0;
      for (const attempt of attempts) {
        try { await attempt(); } catch (error) {
          if (!error.message.includes('unavailable in managed DevTools')) throw error;
          blocked += 1;
        }
      }
      console.log(JSON.stringify({blocked}));`;
    const result = await promisify(execFile)(process.execPath, ['--input-type=module', '-e', script], {
      env: process.platform === 'win32'
        ? { SystemRoot: process.env.SystemRoot ?? 'C:\\Windows', PATH: path.dirname(process.execPath) }
        : { PATH: '/usr/bin:/bin' },
      timeout: 10_000, windowsHide: true,
    });
    assert.deepEqual(JSON.parse(result.stdout), { blocked: 15 });
    assert.equal(connections, 0);
    assert.equal(datagrams, 0);
  } finally {
    sender.close();
    udp.close();
    server.closeAllConnections();
    await new Promise((resolve) => server.close(resolve));
  }
});

test('MCP and CDP use distinct object envelopes and a closed CDP never launches a browser', async () => {
  const input = new PassThrough();
  const output = new PassThrough();
  const frames = [];
  output.on('data', (chunk) => frames.push(JSON.parse(chunk)));
  const mux = new Multiplexer(input, output);
  const received = [];
  mux.mcp.onmessage = (message) => received.push(message);
  await mux.mcp.start();
  input.write(JSON.stringify({ v: 1, channel: 'mcp', message: { jsonrpc: '2.0', id: 1, method: 'tools/list' } }) + '\n');
  await turn();
  assert.equal(received[0].method, 'tools/list');
  const cdp = mux.createCdp();
  let reply;
  let closed = 0;
  cdp.onmessage = (message) => { reply = JSON.parse(message); };
  cdp.onclose = () => { closed += 1; };
  cdp.send(JSON.stringify({ id: 1, method: 'Target.getBrowserContexts' }));
  await turn();
  assert.equal(frames[0].channel, 'cdp');
  input.write(JSON.stringify({ v: 1, channel: 'cdp', message: { id: 1, result: {} } }) + '\n');
  assert.deepEqual(reply, { id: 1, result: {} });
  input.write(JSON.stringify({ v: 1, channel: 'closed', message: { reason: 'fixture ended' } }) + '\n');
  assert.equal(closed, 1);
  await turn();
  assert.deepEqual(frames.at(-1), { v: 1, channel: 'closed', message: {} });
  mux.stop();
});

test('a lost browser connection fails only the CDP transport and the next one starts clean', async () => {
  const input = new PassThrough();
  const output = new PassThrough();
  const frames = [];
  output.on('data', (chunk) => frames.push(...chunk.toString().split('\n').filter(Boolean).map((line) => JSON.parse(line))));
  const mux = new Multiplexer(input, output);
  const exit = [];
  mux.onend = (code) => exit.push(code);
  await mux.mcp.start();
  const lost = mux.createCdp();
  let lostClosed = 0;
  lost.onmessage = () => {};
  lost.onclose = () => { lostClosed += 1; };
  lost.send(JSON.stringify({ id: 1, method: 'Runtime.enable', sessionId: 'S1' }));
  input.write(JSON.stringify({ v: 1, channel: 'closed', message: {} }) + '\n');
  await turn();
  assert.equal(lostClosed, 1);
  const next = mux.createCdp();
  const replies = [];
  next.onmessage = (message) => replies.push(JSON.parse(message));
  next.send(JSON.stringify({ id: 1, method: 'Target.getBrowserContexts' }));
  await turn();
  assert.deepEqual(frames.map((frame) => frame.channel), ['cdp', 'closed', 'cdp']);
  input.write(JSON.stringify({ v: 1, channel: 'cdp', message: { id: 1, result: {} } }) + '\n');
  assert.deepEqual(replies, [{ id: 1, result: {} }]);
  assert.deepEqual(exit, []);
  mux.stop();
});

test('malformed, oversized and incomplete envelopes fail closed', async () => {
  for (const frame of [Buffer.from([255, 10]), Buffer.from('{"v":1,"channel":"mcp","message":{},"extra":1}\n'),
    Buffer.alloc(32 * 1024 * 1024 + 1, 65), Buffer.from('{')]) {
    const input = new PassThrough();
    const mux = new Multiplexer(input, new PassThrough());
    const exit = [];
    mux.onend = (code) => exit.push(code);
    await mux.mcp.start();
    input.end(frame);
    await turn();
    assert.deepEqual(exit, [1]);
  }
});

test('root verification has pathless increasing IDs independent of MCP and CDP IDs', async (t) => {
  const { input, frames, exit, mux, reply } = await rootsTransport(t);
  const received = [];
  mux.mcp.onmessage = (message) => received.push(message);
  const first = mux.verifyRoots();
  const second = mux.verifyRoots();
  await turn();
  assert.deepEqual(frames, [
    { v: 1, channel: 'roots', message: { id: 1 } },
    { v: 1, channel: 'roots', message: { id: 2 } },
  ]);
  input.write(`${JSON.stringify({ v: 1, channel: 'mcp', message: {
    jsonrpc: '2.0', id: 1, result: {},
  } })}\n`);
  await turn();
  assert.equal(received.length, 1);
  reply({ id: 2, valid: true });
  assert.equal(await second, true);
  reply({ id: 1, valid: true });
  assert.equal(await first, true);
  assert.deepEqual(exit, []);
});

test('invalid, foreign and duplicate root replies close the connection', async (t) => {
  for (const message of [{ id: 1, valid: false }, { id: 2, valid: true },
    { id: 0, valid: true }, { id: -1, valid: true }, { id: 1.5, valid: true },
    { id: Number.MAX_SAFE_INTEGER + 1, valid: true }, { id: '1', valid: true },
    { id: 1 }, { valid: true }, { id: 1, valid: 'true' },
    { id: 1, valid: true, path: '/untrusted' }]) {
    const fixture = await rootsTransport(t);
    const denied = assert.rejects(fixture.mux.verifyRoots());
    fixture.reply(message);
    await denied;
    assert.deepEqual(fixture.exit, [1]);
    await assert.rejects(fixture.mux.verifyRoots(), /closed/);
  }
  const fixture = await rootsTransport(t);
  const verified = fixture.mux.verifyRoots();
  fixture.reply({ id: 1, valid: true });
  assert.equal(await verified, true);
  fixture.reply({ id: 1, valid: true });
  assert.deepEqual(fixture.exit, [1]);
});

test('revoked roots stop coalesced MCP inputs before preparation', async (t) => {
  const fixture = await rootsTransport(t);
  let prepared = 0;
  fixture.mux.prepareMessage = async (message) => { prepared += 1; return message; };
  const denied = assert.rejects(fixture.mux.verifyRoots(), /roots changed/);
  fixture.input.write([
    { v: 1, channel: 'roots', message: { id: 1, valid: false } },
    { v: 1, channel: 'mcp', message: { jsonrpc: '2.0', id: 2, method: 'tools/list' } },
  ].map((frame) => `${JSON.stringify(frame)}\n`).join(''));
  await denied;
  await turn();
  assert.equal(prepared, 0);
  assert.deepEqual(fixture.exit, [1]);
});

test('root verification is bounded and immediately cancelled on stop, EOF or stream loss', async (t) => {
  for (const reason of ['stop', 'eof', 'input', 'output']) {
    const fixture = await rootsTransport(t);
    let closed = 0;
    fixture.mux.mcp.onclose = () => { closed += 1; };
    const denied = assert.rejects(fixture.mux.verifyRoots(), /closed/);
    if (reason === 'stop') fixture.mux.stop();
    else if (reason === 'eof') fixture.input.end();
    else fixture[reason].destroy();
    await denied;
    await turn();
    assert.equal(closed, 1);
    assert.deepEqual(fixture.exit, reason === 'stop' ? [] : reason === 'eof' ? [0] : [1]);
  }
  const fixture = await rootsTransport(t);
  const results = await Promise.allSettled(Array.from({ length: 9 }, () => fixture.mux.verifyRoots()));
  assert(results.every((result) => result.status === 'rejected'));
  assert.deepEqual(fixture.exit, [1]);
});

test('root verification allows the lazy browser deadline but expires without a host reply', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const fixture = await rootsTransport(t);
  let completed = false;
  const pending = fixture.mux.verifyRoots();
  const denied = assert.rejects(pending, /closed/);
  void pending.then(() => { completed = true; }, () => { completed = true; });
  t.mock.timers.tick(179_999);
  await turn();
  assert.equal(completed, false);
  assert.deepEqual(fixture.exit, []);
  t.mock.timers.tick(1);
  await denied;
  assert.deepEqual(fixture.exit, [1]);
});

test('a burst of small messages waits for a slow output consumer', async () => {
  const output = new PassThrough({ highWaterMark: 1 });
  const mux = new Multiplexer(new PassThrough(), output);
  const exit = [];
  mux.onend = (code) => exit.push(code);
  await mux.mcp.start();
  const sent = Array.from({ length: 1000 }, (_, id) => mux.mcp.send({ jsonrpc: '2.0', id, result: {} }));
  await turn();
  assert.deepEqual(exit, []);
  let lines = 0;
  output.on('data', (chunk) => { lines += chunk.toString().split('\n').length - 1; });
  await Promise.all(sent);
  await turn();
  assert.equal(lines, 1000);
  assert.deepEqual(exit, []);
  mux.stop();
});

test('a stalled output consumer cannot grow the transport queue past its byte limit', async () => {
  const mux = new Multiplexer(new PassThrough(), new PassThrough({ highWaterMark: 1 }));
  const exit = [];
  mux.onend = (code) => exit.push(code);
  await mux.mcp.start();
  const large = 'x'.repeat(1024 * 1024);
  const results = await Promise.allSettled(Array.from({ length: 65 }, (_, id) =>
    mux.mcp.send({ jsonrpc: '2.0', id, result: { large } })));
  assert(results.every((result) => result.status === 'rejected'));
  assert.deepEqual(exit, [1]);
});

test('browser cleanup disconnects and discards abandoned connections without Browser.close', async () => {
  let disconnects = 0;
  const browser = new EventEmitter();
  browser.connected = true;
  browser.disconnect = async () => { disconnects += 1; browser.connected = false; };
  browser.close = () => assert.fail('must not close the managed browser');
  let calls = 0;
  let complete;
  const manager = new ManagedBrowser({ createCdp: () => ({}), closeCdp() {} }, {
    connect: (options) => {
      calls += 1;
      assert.deepEqual(Object.keys(options).sort(), ['defaultViewport', 'handleDevToolsAsPage', 'protocolTimeout', 'targetFilter', 'transport']);
      for (const type of ['browser', 'tab', 'page', 'iframe', 'worker']) {
        assert.equal(options.targetFilter({ type: () => type, url: () => '' }), true);
        assert.equal(options.targetFilter({ type: () => type, url: () => 'about:blank' }), true);
        assert.equal(options.targetFilter({ type: () => type, url: () => 'chrome://settings/' }), false);
      }
      return new Promise((resolve) => { complete = resolve; });
    },
  });
  assert.equal(calls, 0);
  const pending = manager.ensureBrowser();
  manager.abandonPendingAttempt();
  complete(browser);
  await assert.rejects(pending, /abandoned/);
  assert.equal(disconnects, 1);
  await manager.close();
  await assert.rejects(manager.ensureBrowser(), /closed/);
});

test('script inputs become private snapshots, uploads are refused and outputs cannot write to host shares', async () => {
  const previous = process.cwd();
  const oldTemp = Object.fromEntries(['TMPDIR', 'TEMP', 'TMP'].map((name) => [name, process.env[name]]));
  const temp = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'cm-devtools-files-')));
  const state = path.join(temp, 'state');
  const root = path.join(temp, 'shared');
  fs.mkdirSync(state, { mode: 0o700 });
  fs.mkdirSync(root);
  const source = path.join(root, 'fixture.txt');
  fs.writeFileSync(source, 'authorized fixture');
  const outsideDirectory = path.join(temp, 'outside');
  fs.mkdirSync(outsideDirectory);
  const outside = path.join(outsideDirectory, 'outside.txt');
  fs.writeFileSync(outside, 'unshared fixture');
  try {
    const windows = process.platform === 'win32';
    const redirected = path.join(temp, 'redirected-state');
    fs.mkdirSync(redirected);
    fs.symlinkSync(outsideDirectory, path.join(redirected, 'artifacts'), windows ? 'junction' : 'dir');
    assert.throws(() => trustedArguments(['--state-dir', redirected, '--roots-json', '[]']));
    assert.deepEqual(fs.readdirSync(outsideDirectory), ['outside.txt']);
    const access = trustedArguments(['--state-dir', windows ? `\\\\?\\${state}` : state,
      '--roots-json', JSON.stringify([windows ? `\\\\?\\${root}` : root])]);
    const expected = rootIdentity(root);
    access.setRootVerifier(async () => rootIdentity(root) === expected);
    for (const isolatedContext of ['', 'another-profile', null]) {
      await assert.rejects(access.prepare({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: {
        name: 'new_page', arguments: { url: 'about:blank', isolatedContext },
      } }), (error) => error.code === 'CM_CONTEXT_UNAVAILABLE'
        && error.message.includes('omit isolatedContext'));
    }
    const input = windows ? `/mnt/cm-host/${source[0].toLowerCase()}/${source.slice(3).replaceAll('\\', '/')}` : source;
    const original = { jsonrpc: '2.0', id: 1, method: 'tools/call', params: {
      name: 'evaluate_script', arguments: { sourcePath: input },
    } };
    const mapped = await access.prepare(original);
    const copied = mapped.params.arguments.sourcePath;
    assert.notEqual(copied, source);
    assert.equal(fs.readFileSync(copied, 'utf8'), 'authorized fixture');
    assert.equal(original.params.arguments.sourcePath, input);
    fs.symlinkSync(windows ? outsideDirectory : outside, path.join(root, 'link'), windows ? 'junction' : 'file');
    await assert.rejects(access.prepare({ ...original, params: { name: 'evaluate_script', arguments: {
      sourcePath: path.join(root, 'link', ...(windows ? ['outside.txt'] : [])),
    } } }));
    await assert.rejects(access.prepare({ ...original, params: { name: 'upload_file', arguments: { filePaths: [source] } } }), /File uploads are unavailable/);
    await assert.rejects(access.prepare({ ...original, params: { name: 'take_screenshot', arguments: { filePath: source } } }));
    const output = await access.prepare({ ...original, params: { name: 'take_screenshot', arguments: { filePath: 'shot.png' } } });
    assert.equal(output.params.arguments.filePath, path.join(access.artifacts.path, 'shot.png'));
    await assert.rejects(access.prepare({ ...original, params: { name: 'evaluate_script', arguments: { sourcePath: 'https://127.0.0.1/fixture' } } }));
    const initialize = await access.prepare({ method: 'initialize', params: { capabilities: { roots: { listChanged: true }, logging: {} } } });
    assert.deepEqual(initialize.params.capabilities, { logging: {} });
    assert.throws(() => trustedArguments(['--browser-url', 'http://127.0.0.1', '--roots-json', '[]']));
    assert.equal(fs.readFileSync(source, 'utf8'), 'authorized fixture');
  } finally {
    process.chdir(previous);
    for (const [name, value] of Object.entries(oldTemp)) {
      if (value === undefined) delete process.env[name]; else process.env[name] = value;
    }
    fs.rmSync(temp, { recursive: true });
  }
});

test('shared roots require host verification while initialization and rootless files remain available', async () => {
  await withFiles(async ({ state, root, access }) => {
    const source = path.join(root, 'fixture.txt');
    fs.writeFileSync(source, 'owned');
    await access.prepare({ method: 'initialize', params: { capabilities: {} } });
    await access.prepare({ method: 'tools/list' });
    await assert.rejects(access.prepare(fileCall(source)), /could not be verified/);
    access.setRootVerifier(async () => undefined);
    await assert.rejects(access.prepare(fileCall(source)), /could not be verified/);
    assert.throws(() => access.setRootVerifier(async () => true), /Invalid root verifier/);
    const rootless = trustedArguments(['--state-dir', state, '--roots-json', '[]']);
    rootless.setRootVerifier(async () => assert.fail('rootless files do not request shared roots'));
    const result = await rootless.prepare({ method: 'tools/call', params: {
      name: 'take_screenshot', arguments: { filePath: 'own.png' },
    } });
    assert.equal(result.params.arguments.filePath, path.join(rootless.artifacts.path, 'own.png'));
    assert.deepEqual(fs.readdirSync(access.artifacts.path), []);
  });
});

test('shared arguments are canonical lexical paths without probing shared directories', async () => {
  await withFiles(async ({ state, temp }) => {
    const missing = path.join(temp, 'not-present');
    const access = trustedArguments(['--state-dir', state, '--roots-json', JSON.stringify([missing])]);
    assert.deepEqual(access.roots, [{ path: missing }]);
    access.setRootVerifier(async () => false);
    await assert.rejects(access.prepare({ method: 'tools/call', params: { name: 'list_pages' } }));
    for (const root of ['relative', `${temp}${path.sep}..${path.sep}other`,
      `${temp}${path.sep}.`, `${temp}${path.sep}`, 'file:///untrusted', 1, null, {}]) {
      assert.throws(() => trustedArguments(['--state-dir', state, '--roots-json', JSON.stringify([root])]));
    }
  });
});

test('a replaced shared root is rejected before reads and after copies without retaining snapshots', async () => {
  for (const replaceAfterCopy of [false, true]) {
    await withFiles(async ({ access, root }) => {
      const source = path.join(root, 'fixture.txt');
      fs.writeFileSync(source, 'original');
      const expected = rootIdentity(root);
      const replace = () => {
        fs.renameSync(root, `${root}-old`);
        fs.mkdirSync(root);
        fs.writeFileSync(source, 'replacement');
      };
      let checks = 0;
      access.setRootVerifier(async () => {
        checks += 1;
        if (replaceAfterCopy && checks === 2) replace();
        return rootIdentity(root) === expected;
      });
      if (!replaceAfterCopy) replace();
      await assert.rejects(access.prepare(fileCall(source)), /could not be verified/);
      assert.equal(checks, replaceAfterCopy ? 2 : 1);
      assert.deepEqual(fs.readdirSync(access.artifacts.path), []);
      assert.equal(fs.readFileSync(path.join(`${root}-old`, 'fixture.txt'), 'utf8'), 'original');
    });
  }
});

test('private state, artifacts and temporary directory identities remain enforced', async () => {
  for (const name of ['state', 'artifacts', 'temporary']) {
    await withFiles(async ({ access, root }) => {
      const source = path.join(root, 'fixture.txt');
      fs.writeFileSync(source, 'owned');
      access.setRootVerifier(async () => true);
      const original = access[name].path;
      fs.renameSync(original, `${original}-old`);
      fs.mkdirSync(original);
      await assert.rejects(access.prepare(fileCall(source)), /Filesystem root changed/);
      assert.deepEqual(fs.readdirSync(original), []);
    });
  }
});

test('revocation after a private copy rejects it and removes only that owned snapshot', async () => {
  await withFiles(async ({ access, root }) => {
    const source = path.join(root, 'fixture.txt');
    fs.writeFileSync(source, 'owned');
    let checks = 0;
    access.setRootVerifier(async () => ++checks === 1);
    await assert.rejects(access.prepare(fileCall(source)), /could not be verified/);
    assert.equal(checks, 2);
    assert.deepEqual(fs.readdirSync(access.artifacts.path), []);
    assert.equal(fs.readFileSync(source, 'utf8'), 'owned');
  });
});

test('the mux never forwards a copied file when its second root attestation is revoked', { timeout: 5000 }, async (t) => {
  await withFiles(async ({ access, root }) => {
    const fixture = await rootsTransport(t);
    const source = path.join(root, 'fixture.txt');
    fs.writeFileSync(source, 'owned');
    access.setRootVerifier(() => fixture.mux.verifyRoots());
    let forwarded = 0;
    let finished;
    const completion = new Promise((resolve) => { finished = resolve; });
    fixture.mux.prepareMessage = (message) => {
      const preparing = access.prepare(message);
      void preparing.then(finished, finished);
      return preparing;
    };
    fixture.mux.mcp.onmessage = () => { forwarded += 1; };
    fixture.input.write(`${JSON.stringify({ v: 1, channel: 'mcp', message: fileCall(source) })}\n`);
    assert.deepEqual(fixture.frames[0], { v: 1, channel: 'roots', message: { id: 1 } });
    const copied = once(fixture.output, 'data');
    fixture.reply({ id: 1, valid: true });
    const [chunk] = await copied;
    assert.deepEqual(JSON.parse(chunk), { v: 1, channel: 'roots', message: { id: 2 } });
    assert.equal(fs.readdirSync(access.artifacts.path).length, 1);
    fixture.reply({ id: 2, valid: false });
    await completion;
    await turn();
    assert.equal(forwarded, 0);
    assert.deepEqual(fixture.exit, [1]);
    assert.deepEqual(fs.readdirSync(access.artifacts.path), []);
  });
});

test('permission grants retain both prefix siblings and deny an ungranted third sibling', async (t) => {
  const temp = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'cm-prefix-grants-')));
  const state = path.join(temp, 'state');
  const roots = ['mcyshop', 'mcyshop-backend'].map((name) => path.join(temp, name));
  const deniedRoot = path.join(temp, 'mcyshop-private');
  const runtime = fs.realpathSync(path.resolve(import.meta.dirname, '../runtime'));
  const filesModule = pathToFileURL(path.join(runtime, 'cm-files.mjs')).href;
  const transportModule = pathToFileURL(path.join(runtime, 'cm-transport.mjs')).href;
  for (const directory of [state, ...roots, deniedRoot]) fs.mkdirSync(directory, { mode: 0o700 });
  roots.forEach((root, index) => fs.writeFileSync(path.join(root, 'fixture.txt'), `owned-${index}`));
  const deniedFile = path.join(deniedRoot, 'fixture.txt');
  fs.writeFileSync(deniedFile, 'not-granted');
  const expected = roots.map((root) => rootIdentity(root));
  const script = `
    import fs from 'node:fs';
    import path from 'node:path';
    import { trustedArguments } from ${JSON.stringify(filesModule)};
    import { Multiplexer } from ${JSON.stringify(transportModule)};
    const roots = ${JSON.stringify(roots)};
    const files = trustedArguments(['--state-dir', ${JSON.stringify(state)}, '--roots-json', JSON.stringify(roots)]);
    const mux = new Multiplexer(process.stdin, process.stdout);
    files.setRootVerifier(() => mux.verifyRoots());
    await mux.mcp.start();
    try {
      const bareRootMetadata = roots.map(root => {try {fs.lstatSync(root);return 'allowed';} catch(error) {return error.code;}});
      const contents = [];
      for (const root of roots) {
        const mapped = await files.prepare({method:'tools/call',params:{name:'evaluate_script',arguments:{sourcePath:path.join(root,'fixture.txt')}}});
        contents.push(fs.readFileSync(mapped.params.arguments.sourcePath,'utf8'));
      }
      let rawDenied;
      try {fs.readFileSync(${JSON.stringify(deniedFile)});throw Error('ungranted raw read succeeded');}
      catch(error) {if(error.code!=='ERR_ACCESS_DENIED')throw error;rawDenied=error.code;}
      let mappedDenied = false;
      try {await files.prepare({method:'tools/call',params:{name:'evaluate_script',arguments:{sourcePath:${JSON.stringify(deniedFile)}}}});}
      catch {mappedDenied = true;}
      if(!mappedDenied)throw Error('ungranted managed read succeeded');
      mux.stop();process.stdin.destroy();
      console.log(JSON.stringify({probe:true,contents,rawDenied,mappedDenied,bareRootMetadata,snapshots:fs.readdirSync(files.artifacts.path).length}));
    } catch(error) {mux.stop();process.stdin.destroy();console.error(error);process.exitCode=1;}`;
  let child;
  try {
    const result = await new Promise((resolve, reject) => {
      let buffer = '';
      let stderr = '';
      let probe;
      let requests = 0;
      let settled = false;
      const finish = (error) => {
        if (settled) return;
        settled = true;
        clearTimeout(timeout);
        if (error) { child.kill(); reject(error); }
        else resolve({ ...probe, requests });
      };
      child = spawn(process.execPath, ['--experimental-permission', `--allow-fs-read=${runtime}`,
        `--allow-fs-read=${state}`, `--allow-fs-write=${state}`,
        ...roots.map((root) => `--allow-fs-read=${root}`), '--input-type=module', '-e', script], {
        cwd: temp, windowsHide: true,
        env: process.platform === 'win32'
          ? { SystemRoot: process.env.SystemRoot ?? 'C:\\Windows', PATH: path.dirname(process.execPath) }
          : { PATH: '/usr/bin:/bin' },
      });
      const timeout = setTimeout(() => finish(new Error('Permission fixture timed out')), 15_000);
      child.once('error', finish);
      child.stdin.once('error', finish);
      child.stderr.on('data', (chunk) => { stderr += chunk; });
      child.stdout.on('data', (chunk) => {
        try {
          buffer += chunk;
          assert(buffer.length < 1024 * 1024);
          for (;;) {
            const end = buffer.indexOf('\n');
            if (end === -1) break;
            const frame = JSON.parse(buffer.slice(0, end));
            buffer = buffer.slice(end + 1);
            if (frame.probe) { assert.equal(probe, undefined); probe = frame; continue; }
            assert.deepEqual(frame, { v: 1, channel: 'roots', message: { id: ++requests } });
            const valid = roots.every((root, index) => rootIdentity(root) === expected[index]);
            child.stdin.write(`${JSON.stringify({ v: 1, channel: 'roots', message: { id: requests, valid } })}\n`);
          }
        } catch (error) { finish(error); }
      });
      child.once('close', (code) => {
        if (code !== 0 || !probe || buffer) finish(new Error(`Permission fixture failed: ${code}: ${stderr}`));
        else finish();
      });
    });
    assert.deepEqual(result.contents, ['owned-0', 'owned-1']);
    assert.equal(result.rawDenied, 'ERR_ACCESS_DENIED');
    assert.equal(result.mappedDenied, true);
    assert.equal(result.snapshots, 2);
    assert.equal(result.requests, 5);
    t.diagnostic(JSON.stringify({ node: process.version, bareRootMetadata: result.bareRootMetadata,
      verifiedRootRequests: result.requests, ungrantedSiblingDenied: true }));
  } finally {
    if (child && child.exitCode === null) child.kill();
    fs.rmSync(temp, { recursive: true });
  }
});
