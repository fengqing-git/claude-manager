import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useDialogs } from '@/app/dialogs';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockAgyCase } from '@/ipc/mock/agy/cases';
import { useInstanceById } from '@/ipc/queries';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { AgySettingsGroup } from './AgySettingsGroup';

const LOST = new DaemonError({ code: 'internal', message: 'made up' });

function Group() {
  const view = useInstanceById(ids.personal);
  return view ? <AgySettingsGroup view={view} head={<h3>Antigravity</h3>} /> : null;
}

function Opener({ onDone }: { onDone: () => void }) {
  const { open } = useDialogs();
  return (
    <button
      type="button"
      onClick={() => open({ kind: 'agySignIn', instanceId: ids.personal, onDone })}
    >
      開始
    </button>
  );
}

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
  toastQueue.clear();
  vi.restoreAllMocks();
});

/** `provider.signIn` is answered only when the test says so, and then refused. */
function holdSignIn({ client }: MockConnection) {
  const real = client.call.bind(client);
  const waiting: ((reason: unknown) => void)[] = [];
  client.call = ((method: 'provider.signIn', params: never) =>
    method === 'provider.signIn'
      ? new Promise((_, reject) => waiting.push(reject))
      : real(method, params)) as typeof client.call;
  return {
    isAsked: () => waiting.length > 0,
    refuse: () => {
      for (const reject of waiting.splice(0)) reject(LOST);
    },
  };
}

function connect(which: MockAgyCase) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.agy.play(2, which);
  return { connection, signIn: holdSignIn(connection) };
}

const button = (name: string | RegExp) => screen.findByRole('button', { name });

describe('a key that could not be stored', () => {
  it('stays in its form while it is on its way, where cancel waits too', async () => {
    const { connection, signIn } = connect('signedOut');
    const { user, unmount } = renderWithProviders(<Group />, { connection });
    dispose = unmount;
    await user.click(await button('貼上金鑰'));
    await user.type(await screen.findByLabelText('API 金鑰'), 'made-up-key');
    await user.click(await button('儲存金鑰'));
    await waitFor(() => expect(signIn.isAsked()).toBe(true));
    expect(await button('取消')).toBeDisabled();
    await user.keyboard('{Escape}');
    signIn.refuse();
    expect((await screen.findAllByText(/金鑰沒有儲存/)).length).toBeGreaterThan(0);
  });

  it('is told in the sheet, which Escape does not close meanwhile', async () => {
    const { connection, signIn } = connect('signedOut');
    const { user, unmount } = renderWithProviders(<Opener onDone={vi.fn()} />, { connection });
    dispose = unmount;
    await user.click(await button('開始'));
    const sheet = within(await screen.findByRole('dialog'));
    await user.click(await sheet.findByRole('button', { name: '貼上金鑰' }));
    await user.type(await sheet.findByLabelText('API 金鑰'), 'made-up-key{Enter}');
    await waitFor(() => expect(signIn.isAsked()).toBe(true));
    await user.keyboard('{Escape}');
    signIn.refuse();
    expect(await sheet.findByText(/金鑰沒有儲存/)).toBeVisible();
  });

  it('is told beside everything else once the sheet was closed over it', async () => {
    const { connection, signIn } = connect('signedOut');
    const { user, unmount } = renderWithProviders(<Opener onDone={vi.fn()} />, { connection });
    dispose = unmount;
    await user.click(await button('開始'));
    const sheet = within(await screen.findByRole('dialog'));
    await user.click(await sheet.findByRole('button', { name: '貼上金鑰' }));
    await user.type(await sheet.findByLabelText('API 金鑰'), 'made-up-key{Enter}');
    await waitFor(() => expect(signIn.isAsked()).toBe(true));
    await user.click(sheet.getByRole('button', { name: '關閉' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    signIn.refuse();
    await waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(1));
    const [told] = toastQueue.visibleToasts;
    expect(told?.content).toMatchObject({ title: '金鑰沒有儲存', tone: 'error' });
    expect(JSON.stringify(told?.content)).not.toContain('made-up-key');
  });
});

describe('another way that was refused while the first one goes on', () => {
  it('does not say that signing in failed once the first one succeeds', async () => {
    const { connection, signIn } = connect('browserSignIn');
    const { user, unmount } = renderWithProviders(<Group />, { connection });
    dispose = unmount;
    await user.click(await button('沒有自動完成？改用驗證碼'));
    await waitFor(() => expect(signIn.isAsked()).toBe(true));
    signIn.refuse();
    expect(await screen.findByRole('list', { name: '登入進度' })).toBeVisible();
    connection.scenarios.agy.play(2, 'account');
    expect(await screen.findByText('dev@example.com · Google AI Pro')).toBeVisible();
    await waitFor(() => expect(screen.queryByText('沒能登入 Antigravity')).toBeNull());
  });

  it('lets the sheet finish once the first one succeeds', async () => {
    const onDone = vi.fn();
    const { connection, signIn } = connect('browserSignIn');
    const { user, unmount } = renderWithProviders(<Opener onDone={onDone} />, { connection });
    dispose = unmount;
    await user.click(await button('開始'));
    const sheet = within(await screen.findByRole('dialog'));
    await user.click(await sheet.findByRole('button', { name: '沒有自動完成？改用驗證碼' }));
    await waitFor(() => expect(signIn.isAsked()).toBe(true));
    signIn.refuse();
    expect(await sheet.findByRole('list', { name: '登入進度' })).toBeVisible();
    connection.scenarios.agy.play(2, 'account');
    expect(await sheet.findByText('登入好了')).toBeVisible();
    expect(onDone).toHaveBeenCalledTimes(1);
  });
});
