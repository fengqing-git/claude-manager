import { expect, it } from 'vitest';
import { previewPlugins } from '@/ipc/mock/pluginFrames';
import { INITIAL_STATE, pageOfLabel, reduceFeed } from './feed';
import labels from './labels.json';

it('follows the shell’s feed: state first, then each change', () => {
  const plugin = previewPlugins()[0] ?? null;
  const preferences = { appearance: 'dark', language: 'ja' } as const;
  let state = reduceFeed(INITIAL_STATE, { kind: 'state', plugin, preferences, connected: true });
  expect(state).toEqual({ plugin, preferences, connected: true, grant: null, icon: null });
  state = reduceFeed(state, { kind: 'connection', connected: false });
  expect(state.connected).toBe(false);
  state = reduceFeed(state, { kind: 'plugin', plugin: null });
  expect(state.plugin).toBeNull();
  expect(reduceFeed(state, { kind: 'message', json: '{}' })).toBe(state);
  const icon = { dataUrl: 'data:image/png;base64,AA==' };
  state = reduceFeed(state, { kind: 'icon', icon });
  // Connected again: the picture stays until it comes anew.
  state = reduceFeed(state, { kind: 'state', plugin, preferences, connected: true });
  expect(state).toEqual({
    plugin,
    preferences,
    connected: true,
    grant: null,
    icon: icon.dataUrl,
  });
});

it('reads the same from a window’s label as the shell that gave it', () => {
  for (const [label, page] of Object.entries(labels.windows)) {
    expect(pageOfLabel(label), label).toEqual(page);
  }
  for (const label of labels.others) expect(pageOfLabel(label), label).toBeNull();
});

it('knows a floating window by the id after its page, another one each time it opens', () => {
  const storm = { slug: 'weather', page: 'storm', isFloating: true };
  expect(pageOfLabel('plugin-weather:storm:floating-c2d7a1b04f6e4f0d8a3b5e9c7d1f2a60')).toEqual(
    storm,
  );
  expect(pageOfLabel('plugin-weather:storm:floating-00000000000000000000000000000001')).toEqual(
    storm,
  );
  expect(pageOfLabel('plugin-weather:storm:floating')).toBeNull();
});
