import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { previewPlugins } from '@/ipc/mock/pluginFrames';
import type { InstalledPlugin, PluginGrant } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { FloatingWindow } from './FloatingWindow';
import type { FeedMessage, FloatingControls, PluginWindowSource } from './feed';

const ICON = 'data:image/png;base64,AA==';
const weather = previewPlugins()[0] as InstalledPlugin;
const storm: InstalledPlugin = {
  ...weather,
  placements: [
    { id: 'storm', place: 'window', entry: 'ui/storm.html', title: 'Storm', floating: true },
  ],
};

const SESSION: PluginGrant = {
  id: 'g1',
  plugin: 'p',
  slug: 'side-by-side',
  name: '並肩工作',
  peerLabel: 'Mia Chen',
  state: 'active',
  connected: true,
  requestedAt: new Date(Date.now() - 80_000).toISOString(),
  startedAt: new Date(Date.now() - 61_000).toISOString(),
  until: new Date(Date.now() + 3_600_000).toISOString(),
};

const ports: MessagePort[] = [];
let heard: (message: FeedMessage) => void = () => {};
let controls: FloatingControls;
let source: PluginWindowSource;

beforeEach(() => {
  controls = { ready: vi.fn(), drag: vi.fn(), close: vi.fn() };
  source = {
    page: { slug: weather.slug, page: 'storm', isFloating: true },
    floating: controls,
    start(listener) {
      heard = listener;
      return () => {
        heard = () => {};
      };
    },
    call: vi.fn(async () => {}),
    endGrant: vi.fn(async () => {}),
    frameUrl: vi.fn(async () => 'about:blank#storm'),
  };
});

afterEach(() => {
  for (const port of ports.splice(0)) port.close();
});

async function show(plugin: InstalledPlugin | null = storm) {
  const view = renderWithProviders(<FloatingWindow source={source} controls={controls} />);
  await screen.findByRole('banner');
  act(() =>
    heard({
      kind: 'state',
      plugin,
      preferences: { appearance: 'dark', language: 'zh-TW' },
      connected: true,
    }),
  );
  return view;
}

/** Plays the page: it loads, then asks for the bridge and takes the port the app hands it. */
function connect(frame: HTMLIFrameElement) {
  const page = frame.contentWindow as Window;
  vi.spyOn(page, 'postMessage').mockImplementation(((
    _message: unknown,
    _origin: string,
    transfer?: Transferable[],
  ) => {
    ports.push(transfer?.[0] as MessagePort);
  }) as Window['postMessage']);
  fireEvent.load(frame);
  const data = { type: 'cm-plugin:connect', bridge: 1 };
  act(() => {
    window.dispatchEvent(new MessageEvent('message', { data, source: page }));
  });
}

describe('a floating window', () => {
  it('names its plugin in the strip, with its picture once that comes', async () => {
    const view = await show();
    const strip = screen.getByRole('banner');
    expect(within(strip).getByText(weather.name)).toBeVisible();
    expect(strip.querySelector('img')).toBeNull();
    act(() => heard({ kind: 'icon', icon: { dataUrl: ICON } }));
    expect(strip.querySelector('img')).toHaveAttribute('src', ICON);
    expect(document.title).toBe('Storm');
    expect(document.documentElement.dataset.theme).toBe('dark');
    view.unmount();
  });

  it('is ready once its page is, and not before', async () => {
    const view = await show();
    const frame = await screen.findByTitle<HTMLIFrameElement>(/Storm/);
    expect(controls.ready).not.toHaveBeenCalled();
    connect(frame);
    await waitFor(() => expect(controls.ready).toHaveBeenCalledTimes(1));
    view.unmount();
  });

  it('moves by its strip and closes by its button', async () => {
    const view = await show();
    const strip = screen.getByRole('banner');
    fireEvent.pointerDown(within(strip).getByText(weather.name), { button: 0 });
    expect(controls.drag).toHaveBeenCalledTimes(1);
    // Not with the other button, nor from the one that closes.
    fireEvent.pointerDown(strip, { button: 2 });
    const close = within(strip).getByRole('button', { name: '關閉' });
    await view.user.click(close);
    expect(controls.drag).toHaveBeenCalledTimes(1);
    expect(controls.close).toHaveBeenCalledTimes(1);
    view.unmount();
  });

  it('says first who else operates this computer, and ends that at once', async () => {
    const view = await show();
    const name = '為你提供遠端服務的人';
    expect(screen.queryByRole('region', { name })).toBeNull();
    act(() => heard({ kind: 'grant', grant: SESSION }));
    const bar = screen.getByRole('region', { name });
    expect(bar).toHaveTextContent('正在接受「Mia Chen」的遠端服務');
    // Over the strip, whose button stays there.
    const strip = screen.getByRole('banner');
    expect(bar.compareDocumentPosition(strip)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    expect(within(strip).getByRole('button', { name: '關閉' })).toBeVisible();
    // The window moves by it as by the strip, but not by its button.
    fireEvent.pointerDown(bar, { button: 0 });
    await view.user.click(within(bar).getByRole('button', { name: '斷開' }));
    expect(controls.drag).toHaveBeenCalledTimes(1);
    expect(source.endGrant).toHaveBeenCalledExactlyOnceWith('g1');
    act(() => heard({ kind: 'grant', grant: null }));
    expect(screen.queryByRole('region', { name })).toBeNull();
    view.unmount();
  });

  it('says why when its page can’t show, and can still be closed', async () => {
    const view = await show({ ...storm, enabled: false });
    expect(await screen.findByText('插件已停用')).toBeVisible();
    expect(screen.getByRole('button', { name: '關閉' })).toBeVisible();
    act(() => heard({ kind: 'plugin', plugin: null }));
    expect(within(screen.getByRole('banner')).queryByText(weather.name)).toBeNull();
    view.unmount();
  });
});
