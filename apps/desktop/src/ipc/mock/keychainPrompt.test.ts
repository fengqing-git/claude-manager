import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ConnectionState } from '../client';
import { createMockConnection, type MockConnection } from './index';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
  window.history.replaceState(null, '', '/');
});

function changesOf(connection: MockConnection): ConnectionState[] {
  const states: ConnectionState[] = [];
  connection.client.onConnectionChange((state) => states.push(state));
  return states;
}

const DISCONNECTED = { apiError: { code: 'disconnected' } };

describe('macOS asking whether the mock background service may read the keychain', () => {
  it('opens waiting from ?mockService=keychain, and connects once allowed', async () => {
    window.history.replaceState(null, '', '/?mockService=keychain');
    const connection = createMockConnection({ live: true, latency: 0 });
    const states = changesOf(connection);
    expect(connection.client.connectionState()).toBe('waitingForKeychain');
    await expect(connection.client.call('auth.status', null)).rejects.toMatchObject(DISCONNECTED);

    // The connect the mock schedules at start waits for the answer too.
    await vi.advanceTimersByTimeAsync(11_500);
    expect(connection.client.connectionState()).toBe('waitingForKeychain');
    await vi.advanceTimersByTimeAsync(500);
    expect(states).toEqual(['connected']);
    await expect(connection.client.call('auth.status', null)).resolves.toMatchObject({
      state: 'signedIn',
    });
    connection.dispose();
  });

  it('keeps waiting from the switch without background activity', async () => {
    window.history.replaceState(null, '', '/?mockService=keychain');
    const connection = createMockConnection({ live: false, latency: 0 });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(connection.client.connectionState()).toBe('waitingForKeychain');
    connection.dispose();
  });

  it('asks while the app is open, then sends a fresh snapshot once allowed', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await vi.advanceTimersByTimeAsync(0);
    const states = changesOf(connection);
    const snapshots = vi.fn();
    connection.client.subscribe((event) => {
      if (event.event === 'snapshot') snapshots();
    });
    await vi.advanceTimersByTimeAsync(0);
    snapshots.mockClear();

    connection.scenarios.keychainPrompt(2000);
    expect(connection.client.connectionState()).toBe('waitingForKeychain');
    await expect(connection.client.call('instance.list', null)).rejects.toMatchObject(DISCONNECTED);
    await vi.advanceTimersByTimeAsync(1999);
    expect(states).toEqual(['waitingForKeychain']);
    await vi.advanceTimersByTimeAsync(1);
    expect(states).toEqual(['waitingForKeychain', 'connected']);
    expect(snapshots).toHaveBeenCalledTimes(1);
    connection.dispose();
  });

  it('leaves a later hold alone after a restart answered first', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await vi.advanceTimersByTimeAsync(0);
    connection.scenarios.keychainPrompt(5000);
    const restart = connection.host.restartBackgroundService();
    await vi.advanceTimersByTimeAsync(2000);
    await restart;
    expect(connection.client.connectionState()).toBe('connected');

    connection.scenarios.stuckService();
    await vi.advanceTimersByTimeAsync(5000);
    expect(connection.client.connectionState()).toBe('reconnecting');
    connection.dispose();
  });
});
