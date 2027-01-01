import { Outlet } from '@tanstack/react-router';
import { act, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { LinkedWindowInfo } from '@/ipc/client';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import {
  hasLastPlaceFailed,
  holdLastPlace,
  keepLastPlace,
  type LastPlace,
  lastPlace,
  SETTLE_MS,
  settleLastPlace,
} from './lastPlace';
import { useKeepLastPlace } from './useKeepLastPlace';

const { id: account, slot } = sampleInstance('work').instance;
const SESSION = '00000000-0000-4000-8000-000000000001';
const LAST = { account: 'last', tab: 'last' };
const store = () => useTerminalStore.getState();

let dispose = () => {};

function open(path: string, linked: LinkedWindowInfo | null = null) {
  const Page = () => {
    useKeepLastPlace();
    return null;
  };
  const page = () => (
    <LinkedWindowProvider value={linked}>
      <Page />
    </LinkedWindowProvider>
  );
  const opened = renderWithProviders(<Outlet />, {
    path,
    pages: {
      '/': page,
      '/welcome': page,
      '/accounts': page,
      '/accounts/$slot': page,
      '/team': page,
    },
  });
  dispose = opened.unmount;
  return opened;
}

const pass = (milliseconds: number) => act(() => vi.advanceTimersByTimeAsync(milliseconds));

/** Kept in an earlier run of the app. */
function kept(place: LastPlace): void {
  keepLastPlace(place);
  settleLastPlace();
}

/** The accounts are known, and the place on screen has begun to stand. */
const onScreen = () => waitFor(() => expect(hasLastPlaceFailed()).toBe(true));

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ['setTimeout', 'clearTimeout'] });
});

afterEach(() => {
  dispose();
  holdLastPlace(false);
  localStorage.clear();
  store().closeAll();
  vi.useRealTimers();
});

describe('the place the app opens at next', () => {
  it('is the account on screen and its tab, wherever the person goes on to there', async () => {
    const shell = store().openTab(slot, 'shell', '/work');
    const said = store().openTab(slot, 'claude', '/work', { chat: true, resume: SESSION });
    open(`/accounts/${slot}`);
    await onScreen();
    await pass(SETTLE_MS);
    expect(lastPlace()).toEqual({ account, tab: said });
    act(() => store().activateTab(slot, shell));
    await pass(SETTLE_MS);
    expect(lastPlace()).toEqual({ account, tab: shell });
  });

  it('is the chat whose terminal is on screen, or the account alone once it is closed', async () => {
    const chat = store().openTab(slot, 'claude', '/work', {
      chat: true,
      provider: 'codex',
      resume: SESSION,
    });
    store().openTab(slot, 'shell', '/work', {
      continues: { provider: 'codex', session: SESSION, folder: '/work' },
    });
    open(`/accounts/${slot}`);
    await onScreen();
    await pass(SETTLE_MS);
    expect(lastPlace()).toEqual({ account, tab: chat });
    act(() => store().closeTab(chat));
    await pass(SETTLE_MS);
    expect(lastPlace()).toEqual({ account, tab: null });
  });

  it('is the account alone at a new conversation, which does not come back', async () => {
    store().openTab(slot, 'claude', '/work', { chat: true });
    open(`/accounts/${slot}`);
    await onScreen();
    await pass(SETTLE_MS);
    expect(lastPlace()).toEqual({ account, tab: null });
  });

  it.each(['/accounts', '/team'])('is every account’s page from %s, at once', async (path) => {
    kept(LAST);
    open(path);
    await waitFor(() => expect(lastPlace()).toBeNull());
    expect(hasLastPlaceFailed()).toBe(false);
  });

  it.each([
    ['on the way there', '/', null],
    ['at the first-run steps', '/welcome', null],
    ['in a window that shows another computer', `/accounts/${slot}`, mockLinkedWindow()],
  ])('stays what it was %s', async (_, path, linked) => {
    kept(LAST);
    open(path, linked);
    await pass(50);
    await pass(SETTLE_MS);
    expect(lastPlace()).toEqual(LAST);
  });

  it('stays what it was when the first-run steps open instead of it', async () => {
    keepLastPlace(LAST);
    open('/welcome');
    await waitFor(() => expect(lastPlace()).toEqual(LAST));
  });
});

describe('a place just opened', () => {
  /** At an account where one tab has stood, with a second one just come on screen. */
  async function move() {
    const first = store().openTab(slot, 'shell', '/work');
    const second = store().openTab(slot, 'shell', '/work');
    store().activateTab(slot, first);
    const { unmount } = open(`/accounts/${slot}`);
    await onScreen();
    await pass(SETTLE_MS);
    expect(lastPlace()).toEqual({ account, tab: first });
    act(() => store().activateTab(slot, second));
    return { first, second, unmount };
  }

  it('is gone back to only once it has stood a while, from the last move on', async () => {
    const { first } = await move();
    await pass(SETTLE_MS - 1000);
    act(() => store().activateTab(slot, first));
    await pass(SETTLE_MS - 1000);
    // Whatever ends the page by now, the next one starts at every account's.
    expect(lastPlace()).toBeNull();
    expect(hasLastPlaceFailed()).toBe(true);
    await pass(1000);
    expect(lastPlace()).toEqual({ account, tab: first });
    expect(hasLastPlaceFailed()).toBe(false);
  });

  it('is gone back to at once when the app quits, whose tabs go before it does', async () => {
    const { second } = await move();
    act(() => {
      holdLastPlace(true);
      store().closeAll();
    });
    await pass(SETTLE_MS);
    expect(lastPlace()).toEqual({ account, tab: second });
  });

  it('is gone back to at once when the page is loaded again on purpose', async () => {
    const { second } = await move();
    window.dispatchEvent(new Event('pagehide'));
    expect(lastPlace()).toEqual({ account, tab: second });
  });

  it('is not gone back to when the window failed to draw, however long that shows', async () => {
    const { unmount } = await move();
    unmount();
    await pass(SETTLE_MS);
    expect(lastPlace()).toBeNull();
    expect(hasLastPlaceFailed()).toBe(true);
  });
});
