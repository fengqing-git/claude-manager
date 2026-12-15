import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { previewPlugins } from '@/ipc/mock/pluginFrames';
import type { InstalledPlugin } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { type PluginFrameEnvironment, PluginFrameEnvironmentProvider } from './environment';
import { PluginFrame } from './PluginFrame';

const weather = previewPlugins()[0] as InstalledPlugin;
const placement = weather.placements[0] as InstalledPlugin['placements'][number];
const TICKET = 'a'.repeat(32);

const ports: MessagePort[] = [];

afterEach(() => {
  for (const port of ports.splice(0)) port.close();
});

function fakeEnvironment() {
  const listeners = new Set<(json: string) => void>();
  const environment = {
    frameUrl: vi.fn(
      async (slug: string, entry: string) =>
        `http://cmplugin.localhost/${slug}/${entry}?cm-frame=${TICKET}`,
    ),
    call: vi.fn(async (_plugin: string, _page: string, _json: string) => {}),
    onMessage: vi.fn((_plugin: string, _page: string, listener: (json: string) => void) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    }),
  } satisfies PluginFrameEnvironment;
  return {
    environment,
    fromPlugin: (json: string) => {
      for (const listener of listeners) listener(json);
    },
  };
}

let showPlugin: (plugin: InstalledPlugin | null | undefined) => void = () => {};

function Harness({
  initial,
  environment,
}: {
  initial: InstalledPlugin | null | undefined;
  environment: PluginFrameEnvironment;
}) {
  const [plugin, setPlugin] = useState(initial);
  showPlugin = setPlugin;
  return (
    <PluginFrameEnvironmentProvider value={environment}>
      <PluginFrame plugin={plugin} placement={placement} />
    </PluginFrameEnvironmentProvider>
  );
}

function renderFrame(plugin: InstalledPlugin | null | undefined) {
  const fake = fakeEnvironment();
  const rendered = renderWithProviders(<Harness initial={plugin} environment={fake.environment} />);
  return { ...fake, ...rendered };
}

const frameOf = (container: HTMLElement) => container.querySelector('iframe');

/** Plays the page: it loads, asks to connect, and takes the port the app hands it. */
async function connectPage(container: HTMLElement) {
  const frame = await waitFor(() => {
    const found = frameOf(container);
    if (!found?.contentWindow) throw new Error('no frame yet');
    return found;
  });
  const received: Record<string, unknown>[] = [];
  const page: { port: MessagePort | null } = { port: null };
  const target = frame.contentWindow as Window;
  vi.spyOn(target, 'postMessage').mockImplementation(((
    message: unknown,
    _origin: string,
    transfer?: Transferable[],
  ) => {
    expect(message).toEqual({ type: 'cm-plugin:port', bridge: 1 });
    const port = transfer?.[0] as MessagePort;
    ports.push(port);
    page.port = port;
    port.onmessage = (event) => received.push(event.data);
  }) as Window['postMessage']);
  fireEvent.load(frame);
  act(() => {
    window.dispatchEvent(
      new MessageEvent('message', {
        data: { type: 'cm-plugin:connect', bridge: 1 },
        source: target,
      }),
    );
  });
  await waitFor(() => expect(received[0]?.type).toBe('init'));
  return { frame, received, page };
}

describe('a plugin page the app can show', () => {
  it('loads in the sandbox with a fresh address, and shows once it connects', async () => {
    const { container, environment } = renderFrame(weather);
    await waitFor(() => expect(frameOf(container)).not.toBeNull());
    expect(environment.frameUrl).toHaveBeenCalledWith(weather.slug, placement.entry);
    const frame = frameOf(container) as HTMLIFrameElement;
    expect(frame.getAttribute('sandbox')).toBe('allow-scripts');
    expect(frame.getAttribute('allow')).toBe('');
    expect(frame.getAttribute('referrerpolicy')).toBe('no-referrer');
    expect(frame.getAttribute('src')).toBe(
      `http://cmplugin.localhost/${weather.slug}/${placement.entry}?cm-frame=${TICKET}`,
    );
    // Until it connects the app's words cover it and it takes no input.
    expect(container.querySelector('[data-shown]')).toBeNull();
    expect(frame.hasAttribute('inert')).toBe(true);
    expect(screen.getByRole('status')).toBeInTheDocument();

    const { received } = await connectPage(container);
    expect(received[0]).toMatchObject({ type: 'init', page: placement.id, where: 'sidebar' });
    await waitFor(() => expect(container.querySelector('[data-shown]')).not.toBeNull());
    expect(frame.hasAttribute('inert')).toBe(false);
  });

  it('speaks for its own plugin and page alone, both ways', async () => {
    const { container, environment, fromPlugin } = renderFrame(weather);
    const { page, received } = await connectPage(container);
    page.port?.postMessage({
      type: 'message',
      id: 1,
      json: '{"ask":1}',
      plugin: 'another-plugin',
      page: 'another-page',
    });
    await waitFor(() =>
      expect(environment.call).toHaveBeenCalledWith(weather.id, placement.id, '{"ask":1}'),
    );
    expect(environment.onMessage).toHaveBeenCalledWith(
      weather.id,
      placement.id,
      expect.any(Function),
    );
    fromPlugin('{"answer":2}');
    await waitFor(() => expect(received).toContainEqual({ type: 'message', json: '{"answer":2}' }));
  });

  it('takes the page away when it loads anything else, and reloads only from the app', async () => {
    const { container, environment, user } = renderFrame(weather);
    const { frame, page } = await connectPage(container);
    fireEvent.load(frame);
    await waitFor(() => expect(frameOf(container)).toBeNull());
    expect(screen.getByText('畫面已被擋下')).toBeInTheDocument();
    page.port?.postMessage({ type: 'message', id: 2, json: '{}' });
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(environment.call).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '重新載入' }));
    await waitFor(() => expect(frameOf(container)).not.toBeNull());
    expect(environment.frameUrl).toHaveBeenCalledTimes(2);
  });

  it('closes when the plugin stops, and loads again after an update', async () => {
    const { container, environment } = renderFrame(weather);
    const { page } = await connectPage(container);
    act(() => showPlugin({ ...weather, state: 'stopped' }));
    await waitFor(() => expect(frameOf(container)).toBeNull());
    expect(screen.getByText('插件沒有在執行')).toBeInTheDocument();
    page.port?.postMessage({ type: 'message', id: 3, json: '{}' });
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(environment.call).not.toHaveBeenCalled();
    act(() => showPlugin({ ...weather, version: '1.1.0', build: 2 }));
    await waitFor(() => expect(frameOf(container)).not.toBeNull());
    expect(environment.frameUrl).toHaveBeenCalledTimes(2);
  });
});

describe('a plugin page the app cannot show', () => {
  it('tells why the store stopped it, its reason as plain text, without a sign-in', async () => {
    const reason = '<img src=x onerror=alert(1)>Sent account data to an undeclared server.';
    const { container, environment } = renderFrame({
      ...weather,
      blocked: { action: 'disable', reason },
    });
    expect(await screen.findByText('這個插件已被官方停用')).toBeInTheDocument();
    expect(screen.getByText('停用理由')).toBeInTheDocument();
    expect(screen.getByText(reason)).toBeInTheDocument();
    expect(container.querySelector('img, iframe')).toBeNull();
    expect(environment.frameUrl).not.toHaveBeenCalled();
  });

  it('explains a plugin turned off, crashed, stopped or gone, and loads nothing', async () => {
    for (const [plugin, words] of [
      [{ ...weather, enabled: false }, '插件已停用'],
      [{ ...weather, state: 'failed' }, '插件出了問題'],
      [{ ...weather, state: 'stopped' }, '插件沒有在執行'],
      [null, '找不到這個畫面'],
    ] as const) {
      const { container, environment, unmount } = renderFrame(plugin);
      expect(await screen.findByText(words)).toBeInTheDocument();
      expect(frameOf(container)).toBeNull();
      expect(environment.frameUrl).not.toHaveBeenCalled();
      unmount();
    }
  });

  it('never leaves an empty frame while the list loads', async () => {
    const { container } = renderFrame(undefined);
    expect(await screen.findByRole('status')).toHaveTextContent('正在載入…');
    expect(frameOf(container)).toBeNull();
  });
});
