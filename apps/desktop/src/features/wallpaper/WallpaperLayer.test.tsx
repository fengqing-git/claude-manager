import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setUiPreferences } from '@/app/uiPreferences';
import { useTerminalConfig } from '@/features/terminal/useTerminalConfig';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { WallpaperPicture } from './picture';
import { WallpaperLayer } from './WallpaperLayer';
import { uploadWallpaper } from './wallpaperFile';

const loadPicture = vi.hoisted(() => vi.fn());
vi.mock('./picture', () => ({ loadPicture }));

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]);
const PICTURE: WallpaperPicture = {
  version: '0123456789abcdef',
  url: 'blob:wallpaper/1',
  width: 2560,
  height: 1440,
  tones: { brightest: [250, 240, 220], darkest: [20, 16, 40] },
};

async function withWallpaper(): Promise<MockConnection> {
  const connection = createMockConnection({ live: false, latency: 0 });
  const upload = await uploadWallpaper(connection.client, PNG);
  await connection.client.call('wallpaper.set', { upload });
  return connection;
}

/** What a terminal would be configured with, beside the layer. */
let terminal: ReturnType<typeof useTerminalConfig> | null = null;
function TerminalProbe() {
  terminal = useTerminalConfig();
  return null;
}

function stubMedia(matching: string[]) {
  vi.spyOn(window, 'matchMedia').mockImplementation(
    (query: string) =>
      ({
        matches: matching.includes(query),
        media: query,
        addEventListener: () => {},
        removeEventListener: () => {},
      }) as unknown as MediaQueryList,
  );
}

const root = () => document.documentElement;

describe('WallpaperLayer', () => {
  beforeEach(() => {
    loadPicture.mockReset();
    loadPicture.mockResolvedValue(PICTURE);
    terminal = null;
  });

  afterEach(() => {
    setUiPreferences({ reduceTransparency: false });
  });

  it('draws nothing and leaves every surface solid without a wallpaper', async () => {
    const { container, unmount } = renderWithProviders(
      <>
        <WallpaperLayer />
        <TerminalProbe />
      </>,
    );
    await waitFor(() => expect(terminal).not.toBeNull());
    expect(container.querySelector('img')).toBeNull();
    expect(root().dataset.wallpaper).toBeUndefined();
    expect(loadPicture).not.toHaveBeenCalled();
    expect(terminal?.overWallpaper).toBeUndefined();
    expect(terminal?.background).toMatch(/^#/);
    unmount();
  });

  it('puts the picture behind the window and turns the surfaces into tints', async () => {
    const connection = await withWallpaper();
    const { container, unmount } = renderWithProviders(
      <>
        <WallpaperLayer />
        <TerminalProbe />
      </>,
      { connection },
    );

    await waitFor(() => expect(container.querySelector('img')).not.toBeNull());
    const layer = container.querySelector<HTMLElement>('[aria-hidden="true"]');
    expect(layer?.dataset.fit).toBe('fill');
    expect(layer?.style.getPropertyValue('--_blur')).toBe('20px');
    expect(layer?.style.getPropertyValue('--_dim')).toBe('0.3');
    expect(container.querySelector('img')?.getAttribute('src')).toBe(PICTURE.url);
    expect(loadPicture).toHaveBeenCalledWith(connection.client, expect.any(Number));
    expect(root().dataset.wallpaper).toBe('');
    for (const name of ['--wallpaper-sidebar', '--wallpaper-content', '--wallpaper-card']) {
      expect(root().style.getPropertyValue(name)).toMatch(/^\d+(\.\d)?%$/);
    }

    // The terminal lets it through too, as thick as its text needs, on the DOM renderer.
    await waitFor(() => expect(terminal?.overWallpaper).toBe(true));
    expect(terminal?.theme.background).toMatch(/^#[0-9a-f]{6}00$/);
    expect(terminal?.background).toMatch(/^rgb\(\d+ \d+ \d+ \/ [\d.]+%\)$/);

    unmount();
    expect(root().dataset.wallpaper).toBeUndefined();
    expect(root().style.getPropertyValue('--wallpaper-sidebar')).toBe('');
  });

  it('follows a change of how the picture is shown', async () => {
    const connection = await withWallpaper();
    const { container, unmount } = renderWithProviders(<WallpaperLayer />, { connection });
    await waitFor(() => expect(container.querySelector('img')).not.toBeNull());

    await act(() =>
      connection.client.call('prefs.update', { wallpaper: { fit: 'fit', blur: 0, dim: 60 } }),
    );

    const layer = container.querySelector<HTMLElement>('[aria-hidden="true"]');
    await waitFor(() => expect(layer?.dataset.fit).toBe('fit'));
    expect(layer?.dataset.blurred).toBeUndefined();
    expect(layer?.style.getPropertyValue('--_dim')).toBe('0.6');
    // Fitted, a softer copy fills the room around the picture.
    expect(container.querySelectorAll('img')).toHaveLength(2);
    unmount();
  });

  it('keeps every surface solid while the app is asked to reduce transparency', async () => {
    setUiPreferences({ reduceTransparency: true });
    const connection = await withWallpaper();
    const { container, unmount } = renderWithProviders(
      <>
        <WallpaperLayer />
        <TerminalProbe />
      </>,
      { connection },
    );
    await waitFor(() => expect(loadPicture).toHaveBeenCalled());
    await act(async () => {});
    expect(container.querySelector('img')).toBeNull();
    expect(root().dataset.wallpaper).toBeUndefined();
    expect(terminal?.overWallpaper).toBeUndefined();

    act(() => setUiPreferences({ reduceTransparency: false }));
    await waitFor(() => expect(container.querySelector('img')).not.toBeNull());
    expect(root().dataset.wallpaper).toBe('');
    unmount();
  });

  for (const query of [
    '(prefers-reduced-transparency: reduce)',
    '(prefers-contrast: more)',
    '(forced-colors: active)',
  ]) {
    it(`keeps every surface solid with ${query}`, async () => {
      stubMedia([query]);
      const connection = await withWallpaper();
      const { container, unmount } = renderWithProviders(<WallpaperLayer />, { connection });
      // The picture is there; only the surfaces stay solid.
      await waitFor(() => expect(loadPicture).toHaveBeenCalled());
      await act(async () => {});
      expect(container.querySelector('img')).toBeNull();
      expect(root().dataset.wallpaper).toBeUndefined();
      unmount();
    });
  }

  it('shows nothing when the picture can no longer be read', async () => {
    loadPicture.mockResolvedValue(null);
    const connection = await withWallpaper();
    const { container, unmount } = renderWithProviders(<WallpaperLayer />, { connection });
    await waitFor(() => expect(loadPicture).toHaveBeenCalled());
    await act(async () => {});
    expect(container.querySelector('img')).toBeNull();
    expect(root().dataset.wallpaper).toBeUndefined();
    expect(screen.queryByRole('img')).toBeNull();
    unmount();
  });
});
