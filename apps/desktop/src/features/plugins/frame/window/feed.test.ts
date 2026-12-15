import { expect, it } from 'vitest';
import { previewPlugins } from '@/ipc/mock/pluginFrames';
import { INITIAL_STATE, pageOfLabel, reduceFeed } from './feed';

it('follows the shell’s feed: state first, then each change', () => {
  const plugin = previewPlugins()[0] ?? null;
  const preferences = { appearance: 'dark', language: 'ja' } as const;
  let state = reduceFeed(INITIAL_STATE, { kind: 'state', plugin, preferences, connected: true });
  expect(state).toEqual({ plugin, preferences, connected: true });
  state = reduceFeed(state, { kind: 'connection', connected: false });
  expect(state.connected).toBe(false);
  state = reduceFeed(state, { kind: 'plugin', plugin: null });
  expect(state.plugin).toBeNull();
  expect(reduceFeed(state, { kind: 'message', json: '{}' })).toBe(state);
});

it('reads the plugin and page from the window’s label, a plugin loaded from a folder included', () => {
  expect(pageOfLabel('plugin-quota-radar:main')).toEqual({ slug: 'quota-radar', page: 'main' });
  expect(pageOfLabel('plugin-dev--quota-radar:settings-page')).toEqual({
    slug: 'dev--quota-radar',
    page: 'settings-page',
  });
  expect(pageOfLabel('plugin-dev--weather:main')).toEqual({ slug: 'dev--weather', page: 'main' });
  // Only the prefix the daemon gives, once, and only in front.
  expect(pageOfLabel('plugin-dev---weather:main')).toBeNull();
  expect(pageOfLabel('plugin-dev--dev--weather:main')).toBeNull();
  expect(pageOfLabel('plugin-weather--dev:main')).toBeNull();
  expect(pageOfLabel('plugin-dev--:main')).toBeNull();
  expect(pageOfLabel('plugin-Dev--weather:main')).toBeNull();
  expect(pageOfLabel('plugin-dev--weather:Main')).toBeNull();
  expect(pageOfLabel('plugin-dev--weather')).toBeNull();
  expect(pageOfLabel('main')).toBeNull();
});
