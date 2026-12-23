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
import { holdLastPlace } from './lastPlace';
import { requestQuit } from './QuitDialog';

vi.mock('@/features/workspace/WorkspacePage', () => ({ WorkspacePage: () => <p>account</p> }));
vi.mock('@/features/crew/CrewPage', () => ({ CrewPage: () => <p>crew</p> }));

const TIMEOUT = 30_000;
const LONG = { timeout: 10_000 };
const { id: account, slot } = sampleInstance('work').instance;
const SESSIONS = ['00000000-0000-4000-8000-000000000001', '00000000-0000-4000-8000-000000000002'];

let connection: MockConnection;
let close = () => {};

/** The app's window opens, as empty as after a start of the app. */
function open(linked: LinkedWindowInfo | null = null) {
  close();
  useTerminalStore.getState().closeAll();
  holdLastPlace(false);
  resetHostRestore();
  resetHostRecords();
  resetChatHosts();
  restartOnboarding();
  window.location.hash = '#/';
  const { unmount } = render(<App connection={connection} linked={linked} />);
  close = () => {
    unmount();
    close = () => {};
  };
}

const settled = () => new Promise<void>((resolve) => setTimeout(resolve, 50));
const goes = (to: string) => waitFor(() => expect(window.location.hash).toBe(`#${to}`), LONG);
const shown = () => useTerminalStore.getState().active[slot];

beforeEach(async () => {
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
      useTerminalStore.getState().activateTab(slot, 'tab-1');
      await waitFor(() => expect(localStorage.getItem('cm:last-place')).toContain('tab-1'));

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
