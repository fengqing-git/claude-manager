import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { AuthGate } from './AuthGate';
import { useAuthGate } from './useAuthGate';

/** The main window's gate, with a stand-in for the app behind it. */
function MainWindow() {
  const gate = useAuthGate();
  return gate.screen === 'open' ? <p>The app</p> : <AuthGate gate={gate} />;
}

/** The query retries once, a second later, before the gate gives up. */
const GIVES_UP = { timeout: 4000 };
/** The mock takes about two seconds to restart the background service. */
const RESTARTS = { timeout: 4000 };
/** Longer than the sign-in status takes to give up. */
const KEYCHAIN_ALLOWED_AFTER = 2500;
const ALLOWED = { timeout: 5000 };
const KEYCHAIN = { level: 1, name: '請允許 Claude Manager 使用鑰匙圈' } as const;
const LOAD_FAILED = '無法取得登入狀態';
/** What the gate's spinner says once connected. */
const LOADING = '正在載入…';

/** Whether any of the texts was put on screen at all, however briefly. */
function watchFor(...texts: string[]) {
  let isSeen = false;
  const observer = new MutationObserver((records) => {
    for (const record of records) {
      for (const node of record.addedNodes) {
        if (texts.some((text) => node.textContent?.includes(text))) isSeen = true;
      }
    }
  });
  observer.observe(document.body, { childList: true, subtree: true, characterData: true });
  return {
    wasSeen: () => isSeen,
    stop: () => observer.disconnect(),
  };
}

afterEach(() => toastQueue.clear());

describe('a background service that stopped answering', () => {
  it('stops the window at the gate until restarting the service brings it back', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.stuckService(true);
    const { user, unmount } = renderWithProviders(<MainWindow />, { connection });
    await screen.findByRole('heading', { level: 1, name: '無法取得登入狀態' }, GIVES_UP);

    const restart = async () => {
      await user.click(screen.getByRole('button', { name: '重新啟動背景服務…' }));
      const dialog = await screen.findByRole('alertdialog', { name: '重新啟動背景服務？' });
      await user.click(within(dialog).getByRole('button', { name: '重新啟動' }));
    };

    // The first restart fails, and the service still doesn't answer.
    await restart();
    expect(
      await within(screen.getByRole('status')).findByText('無法重新啟動背景服務', {}, RESTARTS),
    ).toBeInTheDocument();
    expect(connection.client.connectionState()).toBe('reconnecting');

    await restart();
    expect(await screen.findByText('The app', {}, RESTARTS)).toBeInTheDocument();
    expect(connection.client.connectionState()).toBe('connected');
    unmount();
  }, 15_000);
});

describe('a background service waiting for macOS to allow the keychain', () => {
  it('asks the person to allow it, with no restart, and opens the app once they do', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.keychainPrompt(KEYCHAIN_ALLOWED_AFTER);
    const others = watchFor(LOAD_FAILED, LOADING);
    const { queryClient, unmount } = renderWithProviders(<MainWindow />, { connection });

    const title = await screen.findByRole('heading', KEYCHAIN);
    expect(
      await within(screen.getByRole('status')).findByText('正在等你允許，允許後會自動繼續…'),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '重新啟動背景服務…' })).toBeNull();
    expect(screen.queryAllByRole('button')).toEqual([]);

    // The sign-in status gives up meanwhile; the same panel stays in its place.
    await waitFor(
      () => expect(queryClient.getQueryState(queryKeys.auth)?.status).toBe('error'),
      GIVES_UP,
    );
    expect(screen.getByRole('heading', KEYCHAIN)).toBe(title);

    // Allowed: the status is read again and the app opens, with neither the error nor the
    // spinner on the way.
    expect(await screen.findByText('The app', {}, ALLOWED)).toBeInTheDocument();
    expect(connection.client.connectionState()).toBe('connected');
    expect(others.wasSeen()).toBe(false);
    others.stop();
    unmount();
  }, 10_000);

  it('says so when reading the sign-in status fails again after it was allowed', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.keychainPrompt(KEYCHAIN_ALLOWED_AFTER);
    const { queryClient, unmount } = renderWithProviders(<MainWindow />, { connection });
    await screen.findByRole('heading', KEYCHAIN);
    await waitFor(
      () => expect(queryClient.getQueryState(queryKeys.auth)?.status).toBe('error'),
      GIVES_UP,
    );
    vi.spyOn(connection.client, 'call').mockRejectedValue(
      new DaemonError(apiError('internal', 'the sign-in status could not be read')),
    );
    const error = watchFor(LOAD_FAILED, '重新啟動背景服務…');
    await waitFor(() => expect(error.wasSeen()).toBe(true), ALLOWED);
    error.stop();

    // The panel is done with once the new error shows, whatever the gate does next.
    const panel = watchFor(KEYCHAIN.name);
    await new Promise((settle) => setTimeout(settle, 1500));
    expect(panel.wasSeen()).toBe(false);
    expect(screen.queryByRole('heading', KEYCHAIN)).toBeNull();
    panel.stop();
    unmount();
  }, 10_000);
});
