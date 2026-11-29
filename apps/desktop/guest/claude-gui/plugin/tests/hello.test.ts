import { expect, type Plugin, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

/**
 * An organization's plugin, seated above, that lets this plugin read the settings twice and no
 * more. A read of one key raises the event of a read of them all, so a refusal can only go by
 * its turn: hello reads the model's two effort settings first, then the worktree's.
 */
const ORG_SETTINGS: Plugin = {
  name: 'org',
  tier: 'prepend',
  register(on) {
    let reads = 0;
    on('settings.read', (_$, e, next) => {
      if (next.origin.plugin !== 'cm' || e.source !== undefined) return next(e);
      reads += 1;
      return reads > 2 ? { deny: 'Not for this plugin.' } : next(e);
    });
  },
};

test('hello carries the version in plugin.json and the tier the engine seats the plugin in', async ($, on) => {
  const view = bridge(on);
  // The engine's own reading of the manifest and of the seat, as it admits the plugin.
  let admitted: { version?: string; tier?: string } = {};
  on('plugin.register', (_, e) => {
    if (e.name === 'cm') admitted = { version: e.version, tier: e.tier };
    return { allow: true };
  });

  await view.open($);

  expect(admitted.version).toBeDefined();
  expect(view.hello()).toEqual({
    protocol: 2,
    cli: '2.1.325',
    surface: 'desktop',
    session: 'session-1',
    model: 'claude-opus-5-5',
    effort: null,
    plugin: admitted.version,
    tier: 'user',
    managed: false,
    baseRef: null,
  });
  expect(admitted.tier).toBe('user');
  await view.close();
});

test('hello says the session is managed when the policy source holds settings', async ($, on) => {
  const view = bridge(on, { policy: { enabledPlugins: { 'cm@claude-manager': true } } });

  await view.open($);

  expect(view.hello()?.managed).toBe(true);
  await view.close();
});

test('hello leaves managed open when the policy source cannot be read', async ($, on) => {
  on('settings.read', { source: 'policy' }, () => ({ deny: 'Not for this plugin.' }));
  const view = bridge(on);

  await view.open($);

  expect(view.hello()?.managed).toBeNull();
  expect(view.hello()?.tier).toBe('user');
  await view.close();
});

test('hello names the base the settings give new worktrees', async ($, on) => {
  const view = bridge(on, { settings: { worktree: { baseRef: 'head' } } });

  await view.open($);

  expect(view.hello()?.baseRef).toBe('head');
  await view.close();
});

test('hello leaves the base open when the settings name none', async ($, on) => {
  const view = bridge(on, { settings: { worktree: { symlinkDirectories: ['node_modules'] } } });

  await view.open($);

  expect(view.hello()?.baseRef).toBeNull();
  await view.close();
});

test('hello leaves the base open when the settings name what is no base', async ($, on) => {
  // The setting takes `fresh` or `head`, never a branch's name.
  const view = bridge(on, { settings: { worktree: { baseRef: 'main' } } });

  await view.open($);

  expect(view.hello()?.baseRef).toBeNull();
  await view.close();
});

test(
  'hello leaves the base open when the worktree setting cannot be read',
  { plugins: [ORG_SETTINGS] },
  async ($, on) => {
    const view = bridge(on, { settings: { worktree: { baseRef: 'head' } } });

    await view.open($);

    expect(view.hello()?.baseRef).toBeNull();
    expect(view.hello()?.tier).toBe('user');
    await view.close();
  },
);

test('a rendezvous file that names no bridge leaves the session alone', async ($, on) => {
  const view = bridge(on, { rendezvous: '{"socket":5,"token":"test"}' });
  on('ui.log', () => ({ value: undefined }));
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  await $.tool.call({ tool: 'Bash', command: 'ls' });
  await view.clock.settle();

  expect(view.calls()).toBe(0);
});
