import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import type { DaemonEvent } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { readGuestBrowser, useGuestBrowser } from './guestBrowser';
import { useGuestBrowserToasts } from './useGuestBrowserToasts';

const TURNED_ON = '帳號瀏覽器已改用沙箱裡的 Google Chrome';
const TURNED_OFF = '帳號瀏覽器已改回內建瀏覽器';

function Probe() {
  useGuestBrowserToasts();
  return <output aria-label="browser">{useGuestBrowser() ? 'chrome' : 'built-in'}</output>;
}

async function renderProbe(guestBrowser = false) {
  const connection = createMockConnection({ live: false, latency: 0, guestBrowser });
  const view = renderWithProviders(<Probe />, { connection });
  await waitFor(() =>
    expect(view.queryClient.getQueryData(queryKeys.guestBrowser)).toBe(guestBrowser),
  );
  return view;
}

/** Lets the mock's events and the effects they cause run. */
async function settle() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

afterEach(() => toastQueue.clear());

describe('the accounts’ browser as the daemon says', () => {
  it('is the built-in one until the snapshot says otherwise', async () => {
    const connection = createMockConnection({ live: false, latency: 0, guestBrowser: true });
    // Events wait until let through, as if the background service had not answered yet.
    const subscribe = connection.client.subscribe.bind(connection.client);
    const held: (() => void)[] = [];
    vi.spyOn(connection.client, 'subscribe').mockImplementation((listener) =>
      subscribe((event: DaemonEvent) => held.push(() => listener(event))),
    );
    const { queryClient, unmount } = renderWithProviders(<Probe />, { connection });
    expect(await screen.findByRole('status', { name: 'browser' })).toHaveTextContent('built-in');
    await settle();
    expect(readGuestBrowser(queryClient)).toBe(false);
    expect(held.length).toBeGreaterThan(0);
    act(() => {
      for (const deliver of held.splice(0)) deliver();
    });
    await waitFor(() =>
      expect(screen.getByRole('status', { name: 'browser' })).toHaveTextContent('chrome'),
    );
    await settle();
    expect(toastQueue.visibleToasts).toHaveLength(0);
    unmount();
  });

  it('follows the team browser as it turns on and off, and so does a read at the time', async () => {
    const { connection, queryClient, unmount } = await renderProbe();
    const shown = () => screen.getByRole('status', { name: 'browser' });
    expect(shown()).toHaveTextContent('built-in');

    connection.scenarios.guestBrowser(true);
    await waitFor(() => expect(shown()).toHaveTextContent('chrome'));
    expect(readGuestBrowser(queryClient)).toBe(true);

    connection.scenarios.guestBrowser(false);
    await waitFor(() => expect(shown()).toHaveTextContent('built-in'));
    expect(readGuestBrowser(queryClient)).toBe(false);
    unmount();
  });
});

describe('word of the team browser turning on or off', () => {
  it('says nothing of what the first snapshot says', async () => {
    const { unmount } = await renderProbe(true);
    await settle();
    expect(screen.getByRole('status', { name: 'browser' })).toHaveTextContent('chrome');
    expect(toastQueue.visibleToasts).toHaveLength(0);
    unmount();
  });

  it('says once that the company turned it on, and once that it is off again', async () => {
    const { connection, unmount } = await renderProbe();
    connection.scenarios.guestBrowser(true);
    expect(await screen.findByText(TURNED_ON)).toBeVisible();
    expect(screen.getByText(/公司開啟了這項設定/)).toBeVisible();
    // Told again that it is on, it says nothing new.
    connection.scenarios.guestBrowser(true);
    await settle();
    expect(toastQueue.visibleToasts).toHaveLength(1);

    connection.scenarios.guestBrowser(false);
    expect(await screen.findByText(TURNED_OFF, {}, { timeout: 3000 })).toBeVisible();
    expect(toastQueue.visibleToasts.map((toast) => toast.content.title)).toEqual([
      TURNED_OFF,
      TURNED_ON,
    ]);
    unmount();
  });

  it('says nothing when a reconnect finds it as it was', async () => {
    const { connection, queryClient, unmount } = await renderProbe(true);
    connection.scenarios.dropConnection(5);
    await waitFor(() => expect(connection.client.connectionState()).toBe('connected'));
    await settle();
    expect(readGuestBrowser(queryClient)).toBe(true);
    expect(toastQueue.visibleToasts).toHaveLength(0);
    unmount();
  });

  it('tells of a change that happened while the connection was down', async () => {
    const { connection, unmount } = await renderProbe(true);
    connection.scenarios.dropConnection(5);
    // No event reaches the window meanwhile; the next snapshot has it.
    connection.scenarios.guestBrowser(false);
    expect(await screen.findByText(TURNED_OFF, {}, { timeout: 3000 })).toBeVisible();
    expect(toastQueue.visibleToasts).toHaveLength(1);
    unmount();
  });

  it.each([
    ['after', ['auth', 'switch']],
    ['just before', ['switch', 'auth']],
  ] as const)('says nothing of the switch-off heard %s the sign-out', async (_, order) => {
    const { connection, queryClient, unmount } = await renderProbe(true);
    for (const step of order) {
      if (step === 'auth') connection.scenarios.auth('signedOut');
      else connection.scenarios.guestBrowser(false);
    }
    await waitFor(() =>
      expect(queryClient.getQueryData(queryKeys.auth)).toMatchObject({ state: 'signedOut' }),
    );
    await waitFor(() =>
      expect(screen.getByRole('status', { name: 'browser' })).toHaveTextContent('built-in'),
    );
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 800));
    });
    expect(toastQueue.visibleToasts).toHaveLength(0);
    unmount();
  });

  it('speaks the window’s language', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { queryClient, unmount } = renderWithProviders(<Probe />, { connection, language: 'en' });
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.guestBrowser)).toBe(false));
    connection.scenarios.guestBrowser(true);
    expect(
      await screen.findByText('Accounts now use Google Chrome in their sandbox'),
    ).toBeVisible();
    unmount();
  });
});
