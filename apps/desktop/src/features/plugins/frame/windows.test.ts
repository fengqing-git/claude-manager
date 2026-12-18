import { expect, it } from 'vitest';
import { previewPlugins } from '@/ipc/mock/pluginFrames';
import type { InstalledPlugin } from '@/ipc/types';
import { pageOfLabel } from './window/feed';
import { pluginPagePath, windowTitle } from './windows';

const weather = previewPlugins()[0] as InstalledPlugin;
const board = { id: 'board', place: 'window', entry: 'ui/board.html', title: 'Board' } as const;

it('titles a window with one plain line of bounded length', () => {
  expect(windowTitle(weather, board)).toBe('Board – Weather');
  expect(windowTitle(weather, { ...board, title: 'Weather' })).toBe('Weather');
  const hostile = {
    ...weather,
    name: `Evil\u202e\u0000\nName${'x'.repeat(300)}`,
  };
  const title = windowTitle(hostile, { ...board, title: '' });
  expect([...title].some((char) => char < ' ' || char === '\u202e')).toBe(false);
  expect(title.startsWith('EvilName')).toBe(true);
  expect([...title].length).toBeLessThanOrEqual(120);
});

it('reads a window’s own page from the label the shell gave it', () => {
  expect(pageOfLabel('plugin-sample-weather:board')).toEqual({
    slug: 'sample-weather',
    page: 'board',
    isFloating: false,
  });
  const floating = 'plugin-sample-weather:board:floating-c2d7a1b04f6e4f0d8a3b5e9c7d1f2a60';
  expect(pageOfLabel(floating)).toEqual({
    slug: 'sample-weather',
    page: 'board',
    isFloating: true,
  });
  for (const label of [
    'main',
    'plugin-weather',
    'plugin-Weather:board',
    'plugin-weather:Board',
    'plugin-weather:board:other',
    'plugin-weather:board:floating',
    'desktop-1',
  ]) {
    expect(pageOfLabel(label), label).toBeNull();
  }
});

it('leads to a sidebar page by slug and page id', () => {
  expect(pluginPagePath(weather, { ...board, id: 'forecast', place: 'sidebar' })).toBe(
    '/plugins/sample-weather/forecast',
  );
});
