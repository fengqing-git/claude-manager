import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { noticePlacement } from '@/features/pluginNotices/pluginPages';
import { previewPlugins } from '@/ipc/mock/pluginFrames';
import type { InstalledPlugin, PluginPlacement } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { canOpenPlugin, mainPlacement, useOpenPlugin } from './openPlugin';
import { placedPages } from './usePlugins';

const weather = previewPlugins()[0] as InstalledPlugin;
const only = (...placements: PluginPlacement[]): InstalledPlugin => ({ ...weather, placements });
const page = (id: string, place: PluginPlacement['place']): PluginPlacement => ({
  id,
  place,
  entry: `ui/${id}.html`,
  title: id,
});

function OpenButton({ plugin }: { plugin: InstalledPlugin }) {
  const open = useOpenPlugin();
  return (
    <button type="button" onClick={() => open(plugin)}>
      open
    </button>
  );
}

describe('the page “Open” shows', () => {
  it('is a page of its own first, then its window, then its settings', () => {
    expect(mainPlacement(weather)?.id).toBe('forecast');
    expect(mainPlacement(only(page('panel', 'crewPanel'), page('board', 'window')))?.id).toBe(
      'board',
    );
    expect(mainPlacement(only(page('today', 'toolbar'), page('prefs', 'settings')))?.id).toBe(
      'prefs',
    );
    expect(mainPlacement(only(page('today', 'toolbar')))?.id).toBe('today');
    expect(mainPlacement(only())).toBeNull();
  });

  it('is never one that floats, which only the plugin opens', () => {
    const storm: PluginPlacement = { ...page('storm', 'window'), floating: true };
    expect(mainPlacement(only(storm))).toBeNull();
    expect(canOpenPlugin(only(storm))).toBe(false);
    expect(mainPlacement(only(storm, page('prefs', 'settings')))?.id).toBe('prefs');
    expect(placedPages([only(storm, page('board', 'window'))], 'window')).toEqual([
      expect.objectContaining({ placement: page('board', 'window') }),
    ]);
    expect(noticePlacement(only(storm), 'storm')).toBeNull();
  });
});

describe('opening a plugin', () => {
  it('goes to its page', async () => {
    const { user, router } = renderWithProviders(<OpenButton plugin={weather} />);
    await user.click(await screen.findByRole('button', { name: 'open' }));
    await waitFor(() =>
      expect(router.state.location.pathname).toBe('/plugins/sample-weather/forecast'),
    );
  });

  it('goes to the plugins’ settings for a settings page', async () => {
    const { user, router } = renderWithProviders(
      <OpenButton plugin={only(page('prefs', 'settings'))} />,
    );
    await user.click(await screen.findByRole('button', { name: 'open' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/settings/plugins'));
  });

  it('opens its window for a window page', async () => {
    const opened = vi.spyOn(window, 'open').mockReturnValue(null);
    const { user, router } = renderWithProviders(
      <OpenButton plugin={only(page('board', 'window'))} />,
    );
    await user.click(await screen.findByRole('button', { name: 'open' }));
    await waitFor(() => expect(opened).toHaveBeenCalledOnce());
    const url = new URL(String(opened.mock.calls[0]?.[0]));
    expect(url.pathname).toBe('/plugin.html');
    expect(url.searchParams.get('page')).toBe('board');
    expect(router.state.location.pathname).toBe('/');
  });
});
