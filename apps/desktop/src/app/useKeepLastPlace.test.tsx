import { Outlet } from '@tanstack/react-router';
import { act, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { LinkedWindowInfo } from '@/ipc/client';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { keepLastPlace, lastPlace } from './lastPlace';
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

/** Long enough for the accounts to be known. */
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 50)));

afterEach(() => {
  dispose();
  localStorage.clear();
  store().closeAll();
});

describe('the place the app opens at next', () => {
  it('is the account on screen and its tab, wherever the person goes on to there', async () => {
    const shell = store().openTab(slot, 'shell', '/work');
    const said = store().openTab(slot, 'claude', '/work', { chat: true, resume: SESSION });
    open(`/accounts/${slot}`);
    await waitFor(() => expect(lastPlace()).toEqual({ account, tab: said }));
    act(() => store().activateTab(slot, shell));
    expect(lastPlace()).toEqual({ account, tab: shell });
  });

  it('is the account alone at a new conversation, which does not come back', async () => {
    store().openTab(slot, 'claude', '/work', { chat: true });
    open(`/accounts/${slot}`);
    await waitFor(() => expect(lastPlace()).toEqual({ account, tab: null }));
  });

  it.each(['/accounts', '/team'])('is every account’s page from %s', async (path) => {
    keepLastPlace(LAST);
    open(path);
    await waitFor(() => expect(lastPlace()).toBeNull());
  });

  it.each([
    ['on the way there', '/', null],
    ['at the first-run steps', '/welcome', null],
    ['in a window that shows another computer', `/accounts/${slot}`, mockLinkedWindow()],
  ])('stays what it was %s', async (_, path, linked) => {
    keepLastPlace(LAST);
    open(path, linked);
    await settle();
    expect(lastPlace()).toEqual(LAST);
  });
});
