import { afterEach, describe, expect, it, vi } from 'vitest';
import { DaemonError } from '../errors';
import type { DaemonEvent, DevStatus } from '../types';
import { LONG_LINE, MARKUP_LINE } from './developerActivity';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';
import { pluginIdOf } from './pluginIds';

const WEATHER = pluginIdOf('dev--weather-card');
const DEV_RADAR = pluginIdOf('dev--quota-radar');
const STORE_RADAR = pluginIdOf('quota-radar');
const PROXY_HEALTH = pluginIdOf('proxy-health');
const APP = '/Users/me/Developer/app';
const MOBILE_APP = '/Users/me/Developer/mobile-app';
const TARGET_MISSING =
  'Rust 1.100.1 has no wasm32-wasip3: rustup target add wasm32-wasip3 --toolchain 1.100.1';

let connection: MockConnection | null = null;

/** A mock daemon starting developer mode as `?dev=` says, and verifying as `?presence=` says. */
function connect(dev?: string, presence?: string): MockConnection {
  const query = new URLSearchParams();
  if (dev) query.set('dev', dev);
  if (presence) query.set('presence', presence);
  window.history.replaceState(null, '', `/?${query.toString()}`);
  connection = createMockConnection({ live: false, latency: 0 });
  return connection;
}

afterEach(() => {
  connection?.dispose();
  connection = null;
  window.history.replaceState(null, '', '/');
});

async function codeOf(promise: Promise<unknown>): Promise<string> {
  try {
    await promise;
  } catch (error) {
    if (error instanceof DaemonError) return error.apiError.code;
    throw error;
  }
  return 'ok';
}

function only<T>(items: readonly T[]): T {
  expect(items).toHaveLength(1);
  const [item] = items;
  if (item === undefined) throw new Error('nothing there');
  return item;
}

function status(mock: MockConnection): Promise<DevStatus> {
  return mock.client.call('plugin.devStatus', null);
}

async function listed(mock: MockConnection, slug: string) {
  const { plugins } = await mock.client.call('plugin.list', null);
  return plugins.find((plugin) => plugin.slug === slug);
}

describe('the mock developer mode', () => {
  it('is not offered to someone who is not a developer', async () => {
    const mock = connect();
    expect(await status(mock)).toEqual({
      access: 'notDeveloper',
      tier: null,
      enabled: false,
      turnedOff: null,
      build: null,
      plugins: [],
    });
    const turnOn = mock.client.call('plugin.devSetEnabled', { enabled: true });
    expect(await codeOf(turnOn)).toBe('not_developer');
    const build = mock.client.call('plugin.devBuild', { folder: APP });
    expect(await codeOf(build)).toBe('developer_mode_off');
    expect(await listed(mock, 'dev--weather-card')).toBeUndefined();
  });

  it('starts off for a developer who has not turned it on', async () => {
    expect(await status(connect('off'))).toEqual({
      access: 'developer',
      tier: 'regular',
      enabled: false,
      turnedOff: null,
      build: null,
      plugins: [],
    });
  });

  it('turns on once the system verified the person, and off without asking', async () => {
    const mock = connect('off');
    const told: DevStatus[] = [];
    mock.client.subscribe((event: DaemonEvent) => {
      if (event.event === 'plugin.devChanged') told.push(event.data);
    });
    const on = await mock.client.call('plugin.devSetEnabled', { enabled: true });
    expect(on).toMatchObject({ access: 'developer', enabled: true, turnedOff: null });
    await vi.waitFor(() => expect(told.at(-1)?.enabled).toBe(true));
    const off = await mock.client.call('plugin.devSetEnabled', { enabled: false });
    expect(off.enabled).toBe(false);
  });

  it.each([
    ['unavailable', 'presence_unavailable'],
    ['cancelled', 'presence_cancelled'],
    ['timedOut', 'presence_timed_out'],
  ])('stays off when the verification answers %s', async (presence, code) => {
    const mock = connect('off', presence);
    const turnOn = mock.client.call('plugin.devSetEnabled', { enabled: true });
    expect(await codeOf(turnOn)).toBe(code);
    expect((await status(mock)).enabled).toBe(false);
  });

  it('shows a first load compiling, until it is cancelled', async () => {
    const mock = connect('building');
    expect((await status(mock)).build).toMatchObject({
      id: 1,
      folder: '/Users/me/Developer/weather-card',
      plugin: null,
      automatic: false,
      state: 'running',
      step: 'build',
      steps: [
        { step: 'check', millis: 412 },
        { step: 'fetch', millis: 2380 },
      ],
      slug: 'weather-card',
      version: '0.3.0',
      line: '   Compiling serde v1.0.219',
      finishedAt: null,
    });
    expect(await codeOf(mock.client.call('plugin.devBuild', { folder: APP }))).toBe('busy');
    await mock.client.call('plugin.devCancel', null);
    expect((await status(mock)).build).toMatchObject({ id: 1, state: 'cancelled', line: null });
    const { build } = await mock.client.call('plugin.devBuild', { folder: APP });
    expect(build).toMatchObject({ id: 2, state: 'succeeded', slug: 'app' });
  });

  it('shows a missing toolchain and a change that does not compile', async () => {
    const mock = connect('failed');
    const { build, plugins } = await status(mock);
    expect(build).toMatchObject({
      id: 3,
      folder: '/Users/me/Developer/word-count',
      plugin: null,
      state: 'failed',
      step: 'fetch',
      steps: [{ step: 'check', millis: 388 }],
      slug: 'word-count',
      version: '0.1.0',
      line: null,
      error: { code: 'rust_target_missing', severity: 'error', message: TARGET_MISSING },
    });
    expect(build?.problems).toEqual([]);
    expect(build?.log?.endsWith(TARGET_MISSING)).toBe(true);

    const weather = only(plugins);
    expect(weather).toMatchObject({
      id: WEATHER,
      slug: 'weather-card',
      name: '天氣卡片',
      folder: '/Users/me/Developer/weather-card',
      version: '0.3.0',
      build: 4,
      autoReload: true,
      waiting: null,
      lastBuild: { id: 2, plugin: WEATHER, automatic: true, state: 'failed', version: '0.3.1' },
    });
    const problems = weather.lastBuild?.problems ?? [];
    expect(problems.map(({ code, file, line, column }) => [code, file, line, column])).toEqual([
      ['compiler', '/Users/me/Developer/weather-card/src/lib.rs', 42, 17],
      ['compiler', '/Users/me/Developer/weather-card/src/forecast.rs', 18, 9],
    ]);
    expect(weather.lastBuild?.error).toMatchObject({ code: 'build_failed', file: null });
    expect(weather.lastBuild?.log).toContain('error[E0308]: mismatched types');
    expect(weather.lastBuild?.log).toContain(' --> src/lib.rs:42:17');
    const running = await listed(mock, 'dev--weather-card');
    expect(running).toMatchObject({ id: WEATHER, state: 'running', version: '0.3.0' });
  });

  it('runs a plugin from a folder next to the store plugin with the same slug', async () => {
    const mock = connect('running');
    const store = await listed(mock, 'quota-radar');
    expect(store).toMatchObject({ id: STORE_RADAR, tier: 'official' });
    expect(store?.dev).toBeUndefined();
    expect(await listed(mock, 'dev--quota-radar')).toMatchObject({
      id: DEV_RADAR,
      name: '額度雷達',
      kind: 'account',
      version: '1.5.0',
      build: 7,
      tier: 'regular',
      publisher: 'Zoe',
      accounts: [ids.work],
      state: 'running',
      dev: { slug: 'quota-radar', folder: '/Users/me/Developer/quota-radar' },
    });
    const { build, plugins } = await status(mock);
    expect(only(plugins)).toMatchObject({ id: DEV_RADAR, slug: 'quota-radar', build: 7 });
    expect(build).toMatchObject({
      state: 'succeeded',
      step: 'install',
      automatic: true,
      plugin: DEV_RADAR,
    });
    const steps = build?.steps.map(({ step }) => step);
    expect(steps).toEqual(['check', 'fetch', 'build', 'pack', 'install']);
  });

  it('stops its plugins when it goes off and starts them again when it comes back', async () => {
    const mock = connect('running');
    await mock.client.call('plugin.devSetEnabled', { enabled: false });
    expect((await listed(mock, 'dev--quota-radar'))?.state).toBe('stopped');
    expect((await listed(mock, 'quota-radar'))?.state).toBe('running');
    const start = mock.client.call('plugin.setEnabled', { plugin: DEV_RADAR, enabled: true });
    expect(await codeOf(start)).toBe('developer_mode_off');
    const reload = mock.client.call('plugin.devReload', { plugin: DEV_RADAR });
    expect(await codeOf(reload)).toBe('developer_mode_off');
    await mock.client.call('plugin.devSetAutoReload', { plugin: DEV_RADAR, enabled: false });
    expect(only((await status(mock)).plugins).autoReload).toBe(false);
    await mock.client.call('plugin.devSetEnabled', { enabled: true });
    expect((await listed(mock, 'dev--quota-radar'))?.state).toBe('running');
  });

  it('says why it went off by itself until the person dismisses it', async () => {
    const mock = connect('turnedOff');
    expect(await status(mock)).toMatchObject({ enabled: false, turnedOff: 'otherPerson' });
    expect((await listed(mock, 'dev--weather-card'))?.state).toBe('stopped');
    const off = await mock.client.call('plugin.devSetEnabled', { enabled: false });
    expect(off).toMatchObject({ enabled: false, turnedOff: null });
  });

  it('leaves a plugin turned off stopped', async () => {
    const mock = connect('disabled');
    const weather = await listed(mock, 'dev--weather-card');
    expect(weather).toMatchObject({ enabled: false, state: 'stopped' });
    expect(only((await status(mock)).plugins).autoReload).toBe(false);
    await mock.client.call('plugin.setEnabled', { plugin: WEATHER, enabled: true });
    expect((await listed(mock, 'dev--weather-card'))?.state).toBe('running');
  });

  it('builds a folder, shows what it may do, and installs it under its own slug', async () => {
    const mock = connect('on');
    const { build, preview } = await mock.client.call('plugin.devBuild', { folder: MOBILE_APP });
    expect(build).toMatchObject({
      folder: MOBILE_APP,
      plugin: null,
      state: 'succeeded',
      step: 'pack',
      slug: 'mobile-app',
      version: '0.1.0',
      error: null,
    });
    expect(build.steps.map(({ step }) => step)).toEqual(['check', 'fetch', 'build', 'pack']);
    if (!preview) throw new Error('no install panel');
    expect(preview).toMatchObject({ folder: MOBILE_APP, replaces: null });
    expect(preview.plugin).toMatchObject({
      id: pluginIdOf('dev--mobile-app'),
      slug: 'dev--mobile-app',
      name: 'Mobile App',
      icon: null,
      publisher: 'Zoe',
      tier: 'regular',
      version: '0.1.0',
      build: 1,
      kind: 'app',
      native: false,
      blocked: null,
    });
    expect(preview.added).toEqual(preview.plugin.abilities);

    const { package: name } = preview.plugin;
    const attached = mock.client.call('plugin.devInstall', { package: name, accounts: [ids.work] });
    expect(await codeOf(attached)).toBe('invalid_request');
    await mock.client.call('plugin.devInstall', { package: name, accounts: [] });
    expect(await listed(mock, 'dev--mobile-app')).toMatchObject({
      id: preview.plugin.id,
      name: 'Mobile App',
      enabled: true,
      state: 'running',
      dev: { slug: 'mobile-app', folder: MOBILE_APP },
    });
    const after = await status(mock);
    expect(only(after.plugins)).toMatchObject({
      id: preview.plugin.id,
      slug: 'mobile-app',
      folder: MOBILE_APP,
      version: '0.1.0',
      build: 1,
      autoReload: true,
      lastBuild: null,
      waiting: null,
    });
    expect(after.build).toMatchObject({ step: 'install', state: 'succeeded' });
    expect(after.build?.plugin).toBe(preview.plugin.id);
    const again = mock.client.call('plugin.devInstall', { package: name, accounts: [] });
    expect(await codeOf(again)).toBe('not_found');
  });

  it('attaches a plugin for accounts to at least one account', async () => {
    const mock = connect('on');
    const folder = '/Users/me/Projects/quota-radar';
    const { preview } = await mock.client.call('plugin.devBuild', { folder });
    const name = preview?.plugin.package ?? '';
    expect(preview?.plugin.kind).toBe('account');
    const none = mock.client.call('plugin.devInstall', { package: name, accounts: [] });
    expect(await codeOf(none)).toBe('invalid_request');
    await mock.client.call('plugin.devInstall', { package: name, accounts: [ids.work] });
    expect((await listed(mock, 'dev--quota-radar'))?.accounts).toEqual([ids.work]);
  });

  it('says so when a folder holds no plugin', async () => {
    const mock = connect('on');
    const folder = '/Users/me/Documents/thesis';
    const { build, preview } = await mock.client.call('plugin.devBuild', { folder });
    expect(preview).toBeNull();
    expect(build).toMatchObject({
      state: 'failed',
      step: 'check',
      steps: [],
      slug: null,
      error: {
        code: 'not_a_plugin',
        severity: 'error',
        message: 'No cm-plugin.json in /Users/me/Documents/thesis.',
      },
      log: null,
    });
    expect(build.problems).toEqual([]);
    expect((await status(mock)).build).toMatchObject({ id: build.id, state: 'failed' });
  });

  it('shows what the compiler said about a folder that does not compile', async () => {
    const mock = connect('on');
    const folder = '/Users/me/Developer/design-system';
    const { build, preview } = await mock.client.call('plugin.devBuild', { folder });
    expect(preview).toBeNull();
    expect(build).toMatchObject({
      state: 'failed',
      step: 'build',
      error: { code: 'build_failed' },
    });
    expect(build.steps.map(({ step }) => step)).toEqual(['check', 'fetch']);
    expect(build.problems.map(({ code, severity, file }) => [code, severity, file])).toEqual([
      ['compiler', 'error', `${folder}/src/tokens.rs`],
      ['compiler', 'warning', `${folder}/src/lib.rs`],
    ]);
  });

  it('replaces a plugin loaded from another folder with the same slug', async () => {
    const mock = connect('failed');
    const folder = '/Users/me/Projects/weather-card';
    const { preview } = await mock.client.call('plugin.devBuild', { folder });
    expect(preview).toMatchObject({
      replaces: '/Users/me/Developer/weather-card',
      plugin: { id: WEATHER, slug: 'dev--weather-card', build: 5 },
      added: { sees: [], does: [], connects: [] },
    });
    const name = preview?.plugin.package ?? '';
    await mock.client.call('plugin.devInstall', { package: name, accounts: [] });
    expect(only((await status(mock)).plugins)).toMatchObject({ id: WEATHER, folder, build: 5 });
    const replaced = await listed(mock, 'dev--weather-card');
    expect(replaced?.dev).toEqual({ slug: 'weather-card', folder });
  });

  it('reloads a plugin at once when it may do nothing more', async () => {
    const mock = connect('failed');
    const { build, preview } = await mock.client.call('plugin.devReload', { plugin: WEATHER });
    expect(preview).toBeNull();
    expect(build).toMatchObject({ plugin: WEATHER, state: 'succeeded', step: 'install' });
    expect(only((await status(mock)).plugins)).toMatchObject({
      version: '0.3.1',
      build: 5,
      lastBuild: null,
    });
    const weather = await listed(mock, 'dev--weather-card');
    expect(weather).toMatchObject({ version: '0.3.1', build: 5, state: 'running' });
  });

  it('waits for the person when a new build may do more', async () => {
    const mock = connect('running');
    const before = await listed(mock, 'dev--quota-radar');
    expect(before?.abilities.does.map(({ scope }) => scope)).not.toContain('notify');
    const { build, preview } = await mock.client.call('plugin.devReload', { plugin: DEV_RADAR });
    expect(build).toMatchObject({ plugin: DEV_RADAR, state: 'succeeded', step: 'pack' });
    expect(preview?.added).toMatchObject({ sees: [], does: [{ scope: 'notify' }], connects: [] });
    expect(preview?.replaces).toBeNull();
    const waiting = only((await status(mock)).plugins);
    expect(waiting).toMatchObject({ build: 7, waiting: { plugin: { build: 8 } } });

    const name = waiting.waiting?.plugin.package ?? '';
    await mock.client.call('plugin.devInstall', { package: name, accounts: [] });
    expect(only((await status(mock)).plugins)).toMatchObject({ build: 8, waiting: null });
    const after = await listed(mock, 'dev--quota-radar');
    expect(after?.abilities.does.map(({ scope }) => scope)).toContain('notify');
    expect(after?.accounts).toEqual([ids.work]);
  });

  it('drops a waiting build when it goes off', async () => {
    const mock = connect('running');
    const { preview } = await mock.client.call('plugin.devReload', { plugin: DEV_RADAR });
    await mock.client.call('plugin.devSetEnabled', { enabled: false });
    expect(only((await status(mock)).plugins).waiting).toBeNull();
    await mock.client.call('plugin.devSetEnabled', { enabled: true });
    const name = preview?.plugin.package ?? '';
    const install = mock.client.call('plugin.devInstall', { package: name, accounts: [] });
    expect(await codeOf(install)).toBe('not_found');
  });

  it('follows a log, keeping only the newest lines of one that writes a lot', async () => {
    const mock = connect('on');
    const newest = await mock.client.call('plugin.devLogs', { plugin: STORE_RADAR });
    expect(newest.lines).toHaveLength(1000);
    expect(newest).toMatchObject({ last: 2400, skipped: false });
    expect(newest.lines[0]?.seq).toBe(1401);
    expect(newest.lines.at(-1)?.seq).toBe(2400);

    const next = await mock.client.call('plugin.devLogs', { plugin: STORE_RADAR, after: 2390 });
    expect(next.lines).toHaveLength(10);
    expect(next.lines[0]?.seq).toBe(2391);
    expect(next.skipped).toBe(false);
    const late = await mock.client.call('plugin.devLogs', { plugin: STORE_RADAR, after: 100 });
    expect(late.skipped).toBe(true);
    const none = await mock.client.call('plugin.devLogs', { plugin: STORE_RADAR, after: 2400 });
    expect(none).toEqual({ lines: [], last: 2400, skipped: false });
  });

  it('keeps what a plugin writes as plain text', async () => {
    const mock = connect('on');
    const logs = await mock.client.call('plugin.devLogs', { plugin: PROXY_HEALTH });
    expect([logs.lines.length, logs.last, logs.skipped]).toEqual([60, 60, false]);
    const [first] = logs.lines;
    expect(first).toMatchObject({ seq: 1, level: 'info', message: 'started proxy-health 1.1.0' });
    const messages = logs.lines.map(({ message }) => message);
    expect(messages).toContain(MARKUP_LINE);
    expect(MARKUP_LINE).toBe('<b>not bold</b> & <script>alert(1)</script>');
    expect(messages).toContain(LONG_LINE);
    expect(LONG_LINE.length).toBeGreaterThan(250);
    const levels = new Set(logs.lines.map(({ level }) => level));
    expect(levels).toEqual(new Set(['debug', 'info', 'warn', 'error']));
    const missing = mock.client.call('plugin.devLogs', { plugin: 'nothing-here' });
    expect(await codeOf(missing)).toBe('not_found');
  });

  it('counts what a plugin called and what it costs', async () => {
    const mock = connect('running');
    const first = await mock.client.call('plugin.devUsage', { plugin: DEV_RADAR });
    expect(first.methods.map(({ method, calls }) => [method, calls])).toEqual([
      ['accounts.list', 128],
      ['accounts.usage', 96],
      ['http.fetch', 54],
      ['account.usage', 41],
      ['chats.list', 9],
      ['notify.send', 6],
    ]);
    expect(first.methods[2]?.denied).toEqual([{ reason: 'denied:host', count: 3 }]);
    expect(first.methods[4]?.denied).toEqual([{ reason: 'denied:permission', count: 9 }]);
    expect(first.methods[5]?.rateLimited).toBe(2);
    expect(first.resources).toMatchObject({
      cpuPercent: 1.6,
      memoryBytes: 41 * 1_048_576,
      memoryLimitBytes: 268_435_456,
      busyLimitMs: 30_000,
      restarts: 1,
      lastRestart: { reason: 'exited with code 101: panicked at src/lib.rs:88:5' },
      timeouts: 2,
    });
    const { plugins } = await status(mock);
    expect(first.resources.runningSince).toBe(only(plugins).loadedAt);
    expect(first.events).toHaveLength(50);
    expect(first.events[0]?.kind).toBe('account.usage');

    const second = await mock.client.call('plugin.devUsage', { plugin: DEV_RADAR });
    expect(second.methods[0]?.calls).toBeGreaterThan(128);
    expect(second.resources.cpuPercent).not.toBe(1.6);
    const store = await mock.client.call('plugin.devUsage', { plugin: STORE_RADAR });
    expect(store.resources.memoryLimitBytes).toBeNull();
  });

  it('reads nothing from a plugin that does not run', async () => {
    const mock = connect('disabled');
    const { resources } = await mock.client.call('plugin.devUsage', { plugin: WEATHER });
    expect(resources).toMatchObject({ cpuPercent: null, memoryBytes: null, runningSince: null });
  });

  it('removes a plugin loaded from a folder', async () => {
    const mock = connect('failed');
    await mock.client.call('plugin.devSetAutoReload', { plugin: WEATHER, enabled: false });
    expect(only((await status(mock)).plugins).autoReload).toBe(false);
    await mock.client.call('plugin.devRemove', { plugin: WEATHER, deleteData: true });
    expect((await status(mock)).plugins).toEqual([]);
    expect(await listed(mock, 'dev--weather-card')).toBeUndefined();
    const again = mock.client.call('plugin.devRemove', { plugin: WEATHER, deleteData: false });
    expect(await codeOf(again)).toBe('not_found');
  });
});
