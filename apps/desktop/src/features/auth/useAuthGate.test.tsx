import { screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName, ParamsOf, ResultOf } from '@/ipc/methods';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { AuthGate } from './AuthGate';
import { screenFor, useAuthGate } from './useAuthGate';

/** The main window's gate, with a stand-in for the app behind it. */
function MainWindow() {
  const gate = useAuthGate();
  return gate.screen === 'open' ? <p>The app</p> : <AuthGate gate={gate} />;
}

/** The query retries once, a second later, before the gate gives up. */
const GIVES_UP = { timeout: 4000 };
/** Longer than the query's retry delay: a loop would have asked again by then. */
const QUIET = 1500;
const PROBLEM = { level: 1, name: '無法取得登入狀態' } as const;
/** What the gate's spinner says once connected. */
const LOADING = '正在載入…';

/** A connected background service that fails every `auth.status`; counts the asks. */
function failingStatus(connection: MockConnection) {
  const call = connection.client.call.bind(connection.client);
  const asked = { count: 0 };
  connection.client.call = async <M extends MethodName>(
    method: M,
    params: ParamsOf<M>,
  ): Promise<ResultOf<M>> => {
    if (method !== 'auth.status') return call(method, params);
    asked.count += 1;
    throw new DaemonError(apiError('internal', 'the sign-in status could not be read'));
  };
  return asked;
}

const sleep = (milliseconds: number) =>
  new Promise((resolve) => window.setTimeout(resolve, milliseconds));

afterEach(() => toastQueue.clear());

describe('a connected background service that fails the sign-in status', () => {
  it('keeps the error up instead of asking again by itself', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const asked = failingStatus(connection);
    const { unmount } = renderWithProviders(<MainWindow />, { connection });
    await screen.findByRole('heading', PROBLEM, GIVES_UP);
    expect(connection.client.connectionState()).toBe('connected');
    // The first ask and the query's own retry.
    expect(asked.count).toBe(2);

    await sleep(QUIET);
    expect(asked.count).toBe(2);
    expect(screen.getByRole('heading', PROBLEM)).toBeInTheDocument();
    expect(screen.queryByText(LOADING)).not.toBeInTheDocument();
    unmount();
  }, 10_000);

  it('asks again when the person tries again or the connection comes back', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const asked = failingStatus(connection);
    const { user, unmount } = renderWithProviders(<MainWindow />, { connection });
    await screen.findByRole('heading', PROBLEM, GIVES_UP);

    await user.click(screen.getByRole('button', { name: '重試' }));
    await screen.findByRole('heading', PROBLEM, GIVES_UP);
    expect(asked.count).toBe(4);

    connection.scenarios.dropConnection(50);
    await waitFor(() => expect(asked.count).toBe(5));
    await screen.findByRole('heading', PROBLEM, GIVES_UP);
    expect(asked.count).toBe(6);

    await sleep(QUIET);
    expect(asked.count).toBe(6);
    unmount();
  }, 15_000);
});

describe('once someone is signed in', () => {
  it('opens the app, and keeps it open while the server cannot be reached', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const status = await connection.client.call('auth.status', null);
    expect(screenFor(status, false)).toBe('open');
    connection.scenarios.auth('offline');
    const offline = await connection.client.call('auth.status', null);
    expect(offline.offlineSince).toBeDefined();
    expect(screenFor(offline, false)).toBe('open');
    connection.scenarios.auth('signedOut');
    expect(screenFor(await connection.client.call('auth.status', null), false)).toBe('signIn');
    connection.dispose();
  });
});
