import assert from 'node:assert/strict';
import { PassThrough } from 'node:stream';
import test from 'node:test';
import { LocalServiceRequests, validLocalServiceParams } from '../runtime/cm-local-services.mjs';
import { Multiplexer } from '../runtime/cm-transport.mjs';
import { registerLocalServiceTools } from '../runtime/cm-local-service-tools.mjs';

const account = '711539af-2e31-455a-bfb8-e42dab51d7f8';
const rule = (target = 'guest', port = 8765, enabled = true) => ({
  instanceId: account, target, port, enabled,
  url: `http://${target === 'guest' ? 'localhost' : 'host.cm.localhost'}:${port}`,
});
const list = (services = []) => ({ services });
const turn = () => new Promise((resolve) => setImmediate(resolve));

test('an incompatible upstream SDK cannot install a partial tool dispatcher', () => {
  let registered = 0;
  const managed = { server: { server: {}, registerTool: () => { registered += 1; } } };
  assert.throws(() => registerLocalServiceTools(managed, {}, {}), /pinned MCP SDK/);
  assert.equal(registered, 0);
});

async function fixture(t) {
  const input = new PassThrough();
  const output = new PassThrough();
  const frames = [];
  const exit = [];
  output.on('data', (data) => frames.push(JSON.parse(data)));
  const mux = new Multiplexer(input, output);
  mux.onend = (code) => exit.push(code);
  await mux.mcp.start();
  t.after(() => mux.stop());
  const reply = (message) => input.write(`${JSON.stringify({ v: 1, channel: 'local_services', message })}\n`);
  return { input, output, frames, exit, mux, request: (...args) => mux.localServices.request(...args), reply };
}

test('local website requests have exact parameters and no account or address selector', () => {
  for (const [method, params] of [['list', {}], ['set', { target: 'guest', port: 1, enabled: true }],
    ['set', { target: 'host', port: 65535, enabled: false }], ['remove', { target: 'guest', port: 8765 }]]) {
    assert(validLocalServiceParams(method, params));
  }
  for (const [method, params] of [['list', { instance: account }], ['list', []], ['list', null],
    ['set', { target: 'guest', port: 8765 }], ['remove', { target: 'guest', port: 8765, enabled: true }],
    ['unknown', {}], ['set', { target: 'guest', port: 8765, enabled: 'true' }]]) {
    assert.equal(validLocalServiceParams(method, params), false);
  }
  for (const port of [0, -1, 65536, 1.5, '8765', NaN, Infinity]) {
    assert.equal(validLocalServiceParams('set', { target: 'guest', port, enabled: true }), false);
  }
  for (const extra of ['instance', 'instanceId', 'address', 'host', 'url', '__proto__']) {
    const params = JSON.parse(`{"target":"guest","port":8765,"enabled":true,"${extra}":"foreign"}`);
    assert.equal(validLocalServiceParams('set', params), false);
  }
});

test('local website wire IDs increase independently and preserve list/set/remove results', async (t) => {
  const f = await fixture(t);
  const first = f.request('list', {});
  const second = f.request('set', { target: 'guest', port: 8765, enabled: true });
  await turn();
  assert.deepEqual(f.frames, [
    { v: 1, channel: 'local_services', message: { id: 1, method: 'list', params: {} } },
    { v: 1, channel: 'local_services', message: { id: 2, method: 'set', params: { target: 'guest', port: 8765, enabled: true } } },
  ]);
  f.reply({ id: 2, result: rule() });
  assert.deepEqual(await second, rule());
  f.reply({ id: 1, result: list([rule()]) });
  assert.deepEqual(await first, list([rule()]));
  const remove = f.request('remove', { target: 'guest', port: 8765 });
  f.reply({ id: 3, result: { removed: true } });
  assert.deepEqual(await remove, { removed: true });
  assert.deepEqual(f.exit, []);
});

test('permission errors return safe messages and leave the transport usable', async (t) => {
  const f = await fixture(t);
  const denied = assert.rejects(f.request('set', { target: 'host', port: 8765, enabled: true }),
    (error) => error.code === 'permission_denied' && !error.message.includes('PRIVATE'));
  f.reply({ id: 1, error: { code: 'permission_denied', message: 'PRIVATE internal message' } });
  await denied;
  const next = f.request('list', {});
  f.reply({ id: 2, result: list() });
  assert.deepEqual(await next, list());
  assert.deepEqual(f.exit, []);
});

test('invalid local website input sends nothing', async (t) => {
  const f = await fixture(t);
  await assert.rejects(f.request('set', { target: 'host', port: 8765, enabled: true, host: '127.0.0.1' }),
    (error) => error.code === 'invalid_request');
  assert.deepEqual(f.frames, []);
});

test('malformed, foreign and duplicate local website replies fail closed', async (t) => {
  for (const message of [{ id: 2, result: list() }, { id: 0, result: list() },
    { id: Number.MAX_SAFE_INTEGER + 1, result: list() }, { id: '1', result: list() },
    { id: 1, result: list(), extra: true }, { id: 1, result: list(), error: {} },
    { id: 1, error: { code: 'unknown', message: 'untrusted' } },
    { id: 1, error: { code: 'unavailable', message: 'bad\nmessage' } },
    { id: 1, result: { services: [], hostControlEnabled: false } },
    { id: 1, error: { code: 'host_control_required', message: 'no longer sent' } },
    { id: 1, result: list([rule(), rule()]) },
    { id: 1, result: list([{ ...rule(), url: 'http://127.0.0.1:8765' }]) },
    { id: 1, result: list([{ ...rule(), instanceId: 'not-a-uuid' }]) },
    { id: 1, result: list(Array.from({ length: 65 }, (_, i) => rule('guest', i + 1))) }]) {
    const f = await fixture(t);
    const rejected = assert.rejects(f.request('list', {}), (error) => error.code === 'closed');
    f.reply(message);
    await rejected;
    assert.deepEqual(f.exit, [1]);
  }
  const f = await fixture(t);
  const first = f.request('list', {});
  f.reply({ id: 1, result: list() });
  await first;
  f.reply({ id: 1, result: list() });
  assert.deepEqual(f.exit, [1]);
});

test('local website frames reject oversize responses and unrelated set results', async (t) => {
  for (const message of [{ id: 1, result: { ...rule(), port: 8766 } },
    { id: 1, result: { ...rule(), extra: 'x'.repeat(32 * 1024) } }]) {
    const f = await fixture(t);
    const rejected = assert.rejects(f.request('set', { target: 'guest', port: 8765, enabled: true }));
    f.reply(message);
    await rejected;
    assert.deepEqual(f.exit, [1]);
  }
});

test('a reply cannot silently switch accounts', async (t) => {
  const f = await fixture(t);
  const first = f.request('list', {});
  f.reply({ id: 1, result: list([rule()]) });
  await first;
  const rejected = assert.rejects(f.request('list', {}));
  f.reply({ id: 2, result: list([{ ...rule(), instanceId: '211539af-2e31-455a-bfb8-e42dab51d7f8' }]) });
  await rejected;
  assert.deepEqual(f.exit, [1]);
});

test('local website capacity is bounded at eight without terminating other MCP operations', async (t) => {
  const f = await fixture(t);
  const requests = Array.from({ length: 8 }, () => f.request('list', {}));
  await assert.rejects(f.request('list', {}), (error) => error.code === 'busy');
  f.reply({ id: 4, result: list() });
  await requests[3];
  const next = f.request('list', {});
  for (const id of [1, 2, 3, 5, 6, 7, 8, 9]) f.reply({ id, result: list() });
  await Promise.all([...requests, next]);
  assert.deepEqual(f.exit, []);
});

test('cancelled local website requests reject immediately and accept only their bounded late reply', async (t) => {
  const f = await fixture(t);
  const controller = new AbortController();
  const rejected = assert.rejects(f.request('list', {}, controller.signal), (error) => error.code === 'cancelled'
    && error.message.includes('may complete') && error.message.includes('list the rules before retrying'));
  controller.abort();
  await rejected;
  f.reply({ id: 1, result: list() });
  const next = f.request('list', {});
  f.reply({ id: 2, result: list() });
  await next;
  assert.deepEqual(f.exit, []);
  const already = new AbortController(); already.abort();
  await assert.rejects(f.request('list', {}, already.signal), (error) => error.code === 'cancelled');
});

test('local website timeout is thirty seconds and does not authorize an unknown outcome', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const f = await fixture(t);
  let settled = false;
  const request = f.request('list', {});
  const denied = assert.rejects(request, (error) => error.code === 'timeout' && error.message.includes('unknown'));
  void request.then(() => { settled = true; }, () => { settled = true; });
  t.mock.timers.tick(29_999);
  await turn();
  assert.equal(settled, false);
  t.mock.timers.tick(1);
  await denied;
  f.reply({ id: 1, result: list() });
  assert.deepEqual(f.exit, []);
});

test('EOF, output errors and stop reject pending local website requests', async (t) => {
  for (const action of ['eof', 'error', 'stop']) {
    const f = await fixture(t);
    const rejected = assert.rejects(f.request('list', {}), (error) => error.code === 'closed');
    if (action === 'eof') f.input.end();
    else if (action === 'error') f.output.emit('error', new Error('test'));
    else f.mux.stop();
    await rejected;
    await assert.rejects(f.request('list', {}), (error) => error.code === 'closed');
  }
});

test('cancelled reply identities share the same eight-request bound', async () => {
  const sent = [];
  const requests = new LocalServiceRequests(async (message) => sent.push(message));
  const waits = Array.from({ length: 8 }, () => {
    const controller = new AbortController();
    const denied = assert.rejects(requests.request('list', {}, controller.signal),
      (error) => error.code === 'cancelled');
    controller.abort();
    return denied;
  });
  await Promise.all(waits);
  await assert.rejects(requests.request('list', {}), (error) => error.code === 'busy');
  assert.equal(sent.length, 8);
  for (const { id } of sent) requests.receive({ id, result: list() });
  const next = requests.request('list', {});
  requests.receive({ id: 9, result: list() });
  await next;
  requests.stop();
});
