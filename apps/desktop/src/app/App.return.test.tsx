// The whole app closed and opened again: what it keeps as the person moves about is where it opens.
import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { restartOnboarding } from '@/features/onboarding/onboardingSession';
import { resetChatHosts } from '@/features/terminal/chatHosts';
import { resetHostRecords } from '@/features/terminal/hostRecord';
import { resetHostRestore } from '@/features/terminal/hostRestore';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { LinkedWindowInfo } from '@/ipc/client';
import { apiError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { APP as CWD } from '@/ipc/mock/chats/tabTestKit';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { sampleInstance } from '@/test/fixtures';
import { App } from './App';
import { hasLastPlaceFailed, holdLastPlace, SETTLE_MS } from './lastPlace';
import { requestQuit } from './QuitDialog';

/** What was kept each time the account's page was drawn. */
const drawn = vi.hoisted(() => [] as (string | null)[]);
vi.mock('@/features/workspace/WorkspacePage', () => ({
  WorkspacePage: () => {
    drawn.push(localStorage.getItem('cm:last-place'));
    return <p>account</p>;
  },
}));
vi.mock('@/features/crew/CrewPage', () => ({ CrewPage: () => <p>crew</p> }));

const TIMEOUT = 30_000;
const LONG = { timeout: 10_000 };
const { id: account, slot } = sampleInstance('work').instance;
const SESSIONS = ['00000000-0000-4000-8000-000000000001', '00000000-0000-4000-8000-000000000002'];

let connection: MockConnection;
let close = () => {};

/** The app's window opens at `hash`, as empty as after a start of the app. */
function open(linked: LinkedWindowInfo | null = null, hash = '#/') {
  close();
  useTerminalStore.getState().closeAll();
  holdLastPlace(false);
  resetHostRestore();
  resetHostRecords();
  resetChatHosts();
  restartOnboarding();
  window.location.hash = hash;
  const { unmount } = render(<App connection={connection} linked={linked} />);
  close = () => {
    unmount();
    close = () => {};
  };
}

const settled = () => new Promise<void>((resolve) => setTimeout(resolve, 50));
const goes = (to: string) => waitFor(() => expect(window.location.hash).toBe(`#${to}`), LONG);
const shown = () => useTerminalStore.getState().active[slot];

/** The background service tells of its accounts only once it is let. */
function holdAccounts(): () => void {
  const { client } = connection;
  const call = client.call.bind(client);
  const subscribe = client.subscribe.bind(client);
  let tell = () => {};
  const isTold = new Promise<void>((resolve) => {
    tell = resolve;
  });
  vi.spyOn(client, 'call').mockImplementation(async (name, params) => {
    if (name === 'instance.list') await isTold;
    return call(name, params as never);
  });
  vi.spyOn(client, 'subscribe').mockImplementation((listener) =>
    subscribe((event) => void isTold.then(() => listener(event))),
  );
  return tell;
}

/** The place on screen has stood long enough to be gone back to. */
async function stands() {
  await waitFor(() => expect(hasLastPlaceFailed()).toBe(true), LONG);
  await act(() => vi.advanceTimersByTimeAsync(SETTLE_MS));
  expect(hasLastPlaceFailed()).toBe(false);
}

beforeEach(async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ['setTimeout', 'clearTimeout'] });
  connection = createMockConnection({ live: false, latency: 0 });
  for (const [order, resume] of SESSIONS.entries()) {
    const record = { v: 1, tab: { id: `tab-${order}`, order, title: 'app', resume } };
    await connection.client.call('chatHost.create', { instance: account, cwd: CWD, record });
  }
});

afterEach(() => {
  close();
  connection.dispose();
  localStorage.clear();
  window.location.hash = '';
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('the app opened again', () => {
  it(
    'is where it was closed: at every account, or at one and the tab on screen',
    async () => {
      open();
      await goes('/accounts');
      await waitFor(() => expect(shown()).toBeDefined());
      window.location.hash = `#/accounts/${slot}`;
      expect(await screen.findByText('account')).toBeInTheDocument();
      act(() => useTerminalStore.getState().activateTab(slot, 'tab-1'));
      await stands();

      open();
      await goes(`/accounts/${slot}`);
      expect(shown()).toBe('tab-1');

      window.location.hash = '#/accounts';
      await waitFor(() => expect(localStorage.getItem('cm:last-place')).toBeNull());
      open();
      await goes('/accounts');
    },
    TIMEOUT,
  );

  it.each([
    ['and the tab it had on screen', 'tab-1'],
    ['alone', null],
  ])(
    'has taken the place away as the page of the account, %s, is drawn first, and never put it back',
    async (_, tab) => {
      const away = JSON.stringify({ isOpening: true });
      localStorage.setItem('cm:last-place', JSON.stringify({ account, tab }));
      const kept = vi.spyOn(Storage.prototype, 'setItem');
      const tell = holdAccounts();
      drawn.length = 0;
      open();
      await screen.findByRole('heading', { name: '帳號', level: 1 }, LONG);
      expect(window.location.hash).toBe('#/');
      tell();
      expect(await screen.findByText('account', {}, LONG)).toBeInTheDocument();
      expect(drawn[0]).toBe(away);
      const places = kept.mock.calls.filter(([key]) => key === 'cm:last-place');
      expect(new Set(places.map(([, value]) => value))).toEqual(new Set([away]));
    },
    TIMEOUT,
  );

  it.each([
    ['the app starts again', '#/'],
    ['its page is loaded again by itself', `#/accounts/${slot}`],
  ])(
    'is at every account when the page died where it had just gone back to, and %s',
    async (_, hash) => {
      localStorage.setItem('cm:last-place', JSON.stringify({ account, tab: 'tab-1' }));
      open();
      await goes(`/accounts/${slot}`);
      open(null, hash);
      await goes('/accounts');
      await waitFor(() => expect(shown()).toBeDefined());
      expect(window.location.hash).toBe('#/accounts');
      expect(localStorage.getItem('cm:last-place')).toBeNull();
    },
    TIMEOUT,
  );

  it(
    'stays where it is when its page is loaded again at a place that had stood',
    async () => {
      localStorage.setItem('cm:last-place', JSON.stringify({ account, tab: 'tab-1' }));
      open();
      await goes(`/accounts/${slot}`);
      await stands();
      open(null, `#/accounts/${slot}`);
      await waitFor(() => expect(shown()).toBeDefined());
      expect(window.location.hash).toBe(`#/accounts/${slot}`);
    },
    TIMEOUT,
  );

  it(
    'is where it was quit from, whose tabs go before the app does',
    async () => {
      const quit = vi.spyOn(connection.host, 'quit').mockResolvedValue();
      localStorage.setItem('cm:last-place', JSON.stringify({ account, tab: 'tab-1' }));
      open();
      await goes(`/accounts/${slot}`);
      await waitFor(() => expect(shown()).toBe('tab-1'));

      act(() => requestQuit());
      await userEvent.click(await screen.findByRole('button', { name: '繼續執行' }, LONG));
      await waitFor(() => expect(quit).toHaveBeenCalled());
      await act(settled);
      expect(useTerminalStore.getState().tabs).toEqual({});
      expect(localStorage.getItem('cm:last-place')).toContain('tab-1');
      open();
      await goes(`/accounts/${slot}`);
      expect(shown()).toBe('tab-1');
    },
    TIMEOUT,
  );

  it(
    'is where the person went on to when it did not quit after all',
    async () => {
      const quit = vi.spyOn(connection.host, 'quit').mockRejectedValue(apiError('internal', 'no'));
      localStorage.setItem('cm:last-place', JSON.stringify({ account, tab: 'tab-1' }));
      open();
      await goes(`/accounts/${slot}`);
      act(() => requestQuit());
      await userEvent.click(await screen.findByRole('button', { name: '全部停止並結束' }, LONG));
      await waitFor(() => expect(quit).toHaveBeenCalledWith({ stopAll: true }));
      window.location.hash = '#/accounts';
      await waitFor(() => expect(localStorage.getItem('cm:last-place')).toBeNull());
    },
    TIMEOUT,
  );

  it(
    'is where a notice leads, and in a window that shows another computer every account of it',
    async () => {
      localStorage.setItem('cm:last-place', JSON.stringify({ account, tab: 'tab-1' }));
      connection.host.simulateNoticeOpen({ kind: 'lineup' });
      open();
      expect(await screen.findByText('crew')).toBeInTheDocument();
      await waitFor(() => expect(shown()).toBeDefined());
      expect(window.location.hash).toContain('/team');

      localStorage.setItem('cm:last-place', JSON.stringify({ account, tab: 'tab-1' }));
      open(mockLinkedWindow());
      await goes('/accounts');
    },
    TIMEOUT,
  );

  it(
    'is where it was closed once the first-run steps are put off again',
    async () => {
      await connection.client.call('prefs.update', { onboardingDone: false });
      localStorage.setItem('cm:last-place', JSON.stringify({ account, tab: 'tab-1' }));
      open();
      await userEvent.click(await screen.findByRole('link', { name: '稍後再說' }, LONG));
      await goes(`/accounts/${slot}`);
      expect(shown()).toBe('tab-1');
    },
    TIMEOUT,
  );
});
