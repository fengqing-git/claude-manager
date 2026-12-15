import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { HostBridge } from './client';
import { desktopAppFor, isFolderProblem, isNotClosed } from './desktopApp';
import { DaemonError } from './errors';

const tauri = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@tauri-apps/api/core')>()),
  invoke: tauri.invoke,
}));

// Only a key for the bridges the mock provides; the shell's own needs nothing of it.
const host = {} as HostBridge;

beforeEach(() => {
  tauri.invoke.mockReset();
  Object.assign(window, { __TAURI_INTERNALS__: {} });
});
afterEach(() => {
  delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
});

describe('taking over an account’s app in the shell', () => {
  it('names Chrome and leaves Claude Desktop unnamed, as opening does', async () => {
    tauri.invoke.mockResolvedValue(undefined);
    const bridge = desktopAppFor(host);
    await bridge.takeOver?.('account-a', 'chrome');
    await bridge.takeOver?.('account-a');
    await bridge.open('account-a', 'chrome');
    expect(tauri.invoke.mock.calls).toStrictEqual([
      ['desktop_take_over', { instance: 'account-a', app: 'chrome' }],
      ['desktop_take_over', { instance: 'account-a' }],
      ['desktop_open', { instance: 'account-a', app: 'chrome' }],
    ]);
  });

  it('tells the shell the person left it there, naming Chrome as opening does', async () => {
    tauri.invoke.mockResolvedValue(undefined);
    const bridge = desktopAppFor(host);
    await bridge.dismiss?.('account-a', 'chrome');
    await bridge.dismiss?.('account-a');
    expect(tauri.invoke.mock.calls).toStrictEqual([
      ['desktop_dismiss', { instance: 'account-a', app: 'chrome' }],
      ['desktop_dismiss', { instance: 'account-a' }],
    ]);
  });

  it('tells a folder it could not have from an app that stayed open there', async () => {
    tauri.invoke.mockRejectedValue({
      code: 'too_many_folders',
      message: 'the shared folder limit is reached',
      params: { limit: '64', step: 'shared_folder' },
    });
    const failure = await desktopAppFor(host)
      .takeOver?.('account-a')
      .catch((error: unknown) => error);
    expect(isFolderProblem(failure)).toBe(true);
    expect(isNotClosed(failure)).toBe(false);
  });

  it('hands back the shell’s refusal as the daemon’s error', async () => {
    tauri.invoke.mockRejectedValue({
      code: 'busy',
      message: 'Claude Desktop is still open elsewhere',
      params: { reason: 'not_closed' },
    });
    const failure = await desktopAppFor(host)
      .takeOver?.('account-a')
      .catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(DaemonError);
    expect(isNotClosed(failure)).toBe(true);
  });
});
