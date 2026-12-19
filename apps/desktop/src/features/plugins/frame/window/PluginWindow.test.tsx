import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { I18nextProvider } from 'react-i18next';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import { previewPlugins } from '@/ipc/mock/pluginFrames';
import type { PluginGrant } from '@/ipc/types';
import type { FeedMessage, PluginWindowSource } from './feed';
import { PluginWindow } from './PluginWindow';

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

function setup(endGrant: PluginWindowSource['endGrant']) {
  let tell: (message: FeedMessage) => void = () => {};
  const source: PluginWindowSource = {
    page: { slug: 'quota-radar', page: 'main', isFloating: false },
    floating: null,
    start(listener) {
      tell = listener;
      return () => {};
    },
    call: () => Promise.resolve(),
    endGrant,
    frameUrl: () => Promise.resolve('about:blank'),
  };
  render(
    <I18nextProvider i18n={i18n}>
      <PluginWindow source={source} />
    </I18nextProvider>,
  );
  const say = (message: FeedMessage) => act(() => tell(message));
  say({
    kind: 'state',
    plugin: previewPlugins()[0] ?? null,
    preferences: { appearance: 'light', language: 'zh-TW' },
    connected: true,
    grant: SESSION,
  });
  return { say, user: userEvent.setup() };
}

const bar = () => screen.findByRole('region', { name: '為你提供遠端服務的人' });

beforeEach(async () => {
  await i18n.changeLanguage('zh-TW');
});

afterEach(() => {
  vi.useRealTimers();
  delete document.documentElement.dataset.theme;
});

it('says above any plugin’s page who operates this computer, until it is over', async () => {
  const end = vi.fn<(id: string) => Promise<void>>().mockResolvedValue();
  const { say, user } = setup(end);
  const region = await bar();
  expect(region).toHaveTextContent('正在接受「Mia Chen」的遠端服務');
  expect(region).toHaveTextContent('並肩工作（官方）');
  expect(within(region).getByRole('timer')).toHaveTextContent(/^00:01:\d\d$/);
  // The system's title bar moves this window; its page may not.
  expect(region.closest('[data-tauri-drag-region]')).toBeNull();
  expect(region.querySelector('[data-tauri-drag-region]')).toBeNull();
  // Its own element ahead of the page's, which can neither draw nor cover it.
  expect(region.compareDocumentPosition(screen.getByRole('main'))).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );

  await user.click(within(region).getByRole('button', { name: '斷開' }));
  expect(end.mock.calls).toEqual([['g1']]);
  expect(within(region).getByRole('button')).toHaveTextContent('正在斷開…');
  say({ kind: 'grant', grant: null });
  expect(screen.queryByRole('region', { name: '為你提供遠端服務的人' })).toBeNull();
});

it('ends it once the background service is back, and sends it again when that failed', async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const end = vi.fn<(id: string) => Promise<void>>().mockRejectedValueOnce(new Error('no'));
  end.mockResolvedValue();
  const { say, user } = setup(end);
  const region = await bar();
  say({ kind: 'connection', connected: false });
  await user.click(within(region).getByRole('button', { name: '斷開' }));
  expect(end).not.toHaveBeenCalled();
  say({ kind: 'connection', connected: true });
  await waitFor(() => expect(end).toHaveBeenCalledTimes(1));
  expect(within(region).getByRole('button')).toHaveTextContent('正在斷開…');
  await act(() => vi.advanceTimersByTimeAsync(10_000));
  expect(end.mock.calls).toEqual([['g1'], ['g1']]);
});
