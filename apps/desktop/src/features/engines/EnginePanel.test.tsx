import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockEngineCase } from '@/ipc/mock/engines';
import { ids } from '@/ipc/mock/fixtures';
import { useInstanceById } from '@/ipc/queries';
import type { ApiError, ClaudeEngine } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { EnginePanel } from './EnginePanel';

const NOT_AUTHORIZED = apiError('engine_not_authorized', 'no', {
  engine: 'desktop',
  email: 'studio@example.com',
});
const signedOut = (engine: ClaudeEngine) => apiError('engine_signed_out', 'no', { engine });

interface Seen {
  onReady: () => void;
  onUse: (engine: ClaudeEngine) => void;
}

function Panel({ error, choice, ...seen }: Seen & { error: ApiError; choice?: ClaudeEngine }) {
  const view = useInstanceById(ids.personal);
  return view ? <EnginePanel view={view} choice={choice} error={error} {...seen} /> : null;
}

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

function open(
  which: MockEngineCase,
  error: ApiError,
  choice?: ClaudeEngine,
  prepare?: (connection: MockConnection) => void,
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.engines(2, which);
  prepare?.(connection);
  const call = vi.spyOn(connection.client, 'call');
  const seen = { onReady: vi.fn(), onUse: vi.fn() };
  const view = renderWithProviders(<Panel error={error} choice={choice} {...seen} />, {
    connection,
  });
  dispose = view.unmount;
  return { ...view, ...seen, call };
}

const agree = async (user: ReturnType<typeof open>['user']) =>
  user.type(await screen.findByRole('textbox', { name: '驗證碼' }), 'code{Enter}');

describe('a conversation that waits for an authorization', () => {
  it('says whose it is, is authorized without a terminal, and starts by itself', async () => {
    const { user, onReady, onUse, call } = open('desktopOnly', NOT_AUTHORIZED);
    expect(await screen.findByRole('heading', { name: '授權後就能開始' })).toBeVisible();
    expect(screen.getByText('studio@example.com')).toBeVisible();
    await user.click(screen.getByRole('button', { name: '授權' }));
    expect(await screen.findByRole('heading', { name: '授權桌面版的帳號' })).toBeVisible();
    expect(onReady).not.toHaveBeenCalled();
    await agree(user);
    expect(await screen.findByText('授權好了')).toBeVisible();
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
    expect(onUse).not.toHaveBeenCalled();
    expect(call.mock.calls.filter(([method]) => method === 'engine.authorize')).toHaveLength(1);
  });

  it('starts by itself when it was authorized elsewhere', async () => {
    const { connection, onReady } = open('desktopOnly', NOT_AUTHORIZED);
    await screen.findByRole('heading', { name: '授權後就能開始' });
    act(() => connection.scenarios.engines(2, 'desktopReady'));
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
  });

  it('does not start over and over when the account looked ready before', async () => {
    const { onReady } = open('desktopReady', NOT_AUTHORIZED);
    expect(await screen.findByRole('button', { name: '授權' })).toBeVisible();
    await new Promise((resolve) => setTimeout(resolve, 1200));
    expect(onReady).not.toHaveBeenCalled();
  });

  it('says that Claude Desktop changed its account', async () => {
    open('changed', NOT_AUTHORIZED);
    expect(
      await screen.findByRole('heading', { name: '桌面版換了帳號，要再授權一次' }),
    ).toBeVisible();
  });

  it('goes on with the CLI instead, where that is signed in', async () => {
    const { user, onUse } = open('bothUnauthorized', NOT_AUTHORIZED, 'desktop');
    await user.click(await screen.findByRole('button', { name: /^改用 CLI（.+）繼續$/ }));
    expect(onUse).toHaveBeenCalledWith('cli');
  });

  it('says that a key keeps it from working, and offers no sign-in', async () => {
    const error = apiError('engine_not_authorized', 'no', { engine: 'desktop', reason: 'key' });
    const { user, onReady } = open('both', error, 'desktop');
    expect(
      await screen.findByRole('heading', { name: '這個 Linux 設了金鑰，桌面版引擎不能用' }),
    ).toBeVisible();
    expect(screen.queryByRole('button', { name: '授權' })).toBeNull();
    expect(screen.getByRole('button', { name: /^改用 CLI（.+）繼續$/ })).toBeVisible();
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    expect(onReady).toHaveBeenCalledTimes(1);
  });

  it('falls back to the CLI’s own sign-in, and goes on with it', async () => {
    const { user, onUse, onReady } = open('desktopOnly', NOT_AUTHORIZED);
    await user.click(await screen.findByRole('button', { name: '登入 CLI' }));
    expect(await screen.findByRole('heading', { name: '登入 CLI' })).toBeVisible();
    await agree(user);
    // 自動 comes to the CLI once it is signed in: the conversation starts as it is.
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
    expect(onUse).not.toHaveBeenCalled();
  });

  it('names another account that agreed, and goes back when that is put aside', async () => {
    const { user, onReady } = open('desktopOnly', NOT_AUTHORIZED, undefined, ({ scenarios }) =>
      scenarios.authorizationEnds('wrongAccount'),
    );
    await user.click(await screen.findByRole('button', { name: '授權' }));
    await agree(user);
    expect(await screen.findByText(/剛才同意的是 someone@example\.org/)).toBeVisible();
    expect(screen.getByRole('button', { name: '再授權一次' })).toBeVisible();
    expect(screen.getByRole('button', { name: '在桌面版換帳號' })).toBeVisible();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '授權後就能開始' })).toBeVisible();
    expect(onReady).not.toHaveBeenCalled();
  });

  it('says it ran out of time', async () => {
    const { user } = open('desktopOnly', NOT_AUTHORIZED, undefined, ({ scenarios }) =>
      scenarios.authorizationEnds('expired'),
    );
    await user.click(await screen.findByRole('button', { name: '授權' }));
    expect(await screen.findByText('授權逾時了')).toBeVisible();
  });
});

describe('a conversation nobody is signed in for', () => {
  it('offers both ways, and starts once the CLI is signed in to', async () => {
    const { user, onReady, call } = open('nobody', signedOut('cli'));
    expect(await screen.findByRole('heading', { name: '這個帳號還沒登入 Claude' })).toBeVisible();
    expect(screen.getByRole('button', { name: '桌面版登入' })).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'CLI 登入' }));
    expect(call).toHaveBeenCalledWith('engine.authorize', {
      instance: ids.personal,
      engine: 'cli',
    });
    await agree(user);
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
  });

  it('goes on to the authorization once Claude Desktop is signed in to', async () => {
    const { connection } = open('nobody', signedOut('cli'));
    await screen.findByRole('heading', { name: '這個帳號還沒登入 Claude' });
    act(() => connection.scenarios.engines(2, 'desktopOnly'));
    expect(await screen.findByRole('button', { name: '授權' })).toBeVisible();
    expect(screen.getByText('studio@example.com')).toBeVisible();
  });

  it('starts as it is once 自動 comes to an engine that works', async () => {
    const { connection, onReady, onUse } = open('nobody', signedOut('cli'));
    await screen.findByRole('heading', { name: '這個帳號還沒登入 Claude' });
    act(() => connection.scenarios.engines(2, 'desktopReady'));
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
    expect(onUse).not.toHaveBeenCalled();
  });

  it('says only the chosen one is signed out, and offers the other', async () => {
    const { user, onUse } = open('cliOnly', signedOut('desktop'), 'desktop');
    expect(await screen.findByRole('heading', { name: '桌面版還沒登入' })).toBeVisible();
    expect(screen.getByRole('button', { name: '開桌面版登入' })).toBeVisible();
    await user.click(screen.getByRole('button', { name: /^改用 CLI（.+）繼續$/ }));
    expect(onUse).toHaveBeenCalledWith('cli');
  });

  it('signs in again where the CLI’s sign-in ended', async () => {
    const { user } = open('cliEnded', apiError('engine_sign_in_ended', 'no', { engine: 'cli' }));
    expect(await screen.findByRole('heading', { name: 'CLI 的登入已結束' })).toBeVisible();
    await user.click(screen.getByRole('button', { name: '登入 CLI' }));
    expect(await screen.findByRole('textbox', { name: '驗證碼' })).toBeVisible();
  });
});
