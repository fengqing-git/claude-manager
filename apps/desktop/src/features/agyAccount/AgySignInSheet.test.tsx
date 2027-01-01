import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { type AgySignInRequest, useDialogs } from '@/app/dialogs';
import { createMockConnection } from '@/ipc/mock';
import type { MockAgyCase, MockAgySignInEnd } from '@/ipc/mock/agy/cases';
import { useInstanceById } from '@/ipc/queries';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AgyNotice } from './AgyNotice';

function Opener(request: Omit<AgySignInRequest, 'instanceId'>) {
  const { open } = useDialogs();
  const view = useInstanceById(ids.personal);
  return (
    <>
      <button
        type="button"
        onClick={() => open({ kind: 'agySignIn', instanceId: ids.personal, ...request })}
      >
        開始
      </button>
      {view && <AgyNotice view={view} />}
    </>
  );
}

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
});

async function openFor(
  which: MockAgyCase,
  {
    end = 'done',
    by = '開始',
    ...request
  }: Partial<AgySignInRequest> & {
    end?: MockAgySignInEnd;
    by?: string;
  } = {},
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.agy.play(2, which);
  connection.scenarios.agy.signInEnds(end);
  const call = vi.spyOn(connection.client, 'call');
  const { user, unmount } = renderWithProviders(<Opener {...request} />, { connection });
  dispose = unmount;
  await user.click(await screen.findByRole('button', { name: by }));
  const sheet = within(await screen.findByRole('dialog', { name: '登入 Personal 的 Antigravity' }));
  return { sheet, user, call, connection };
}

describe('signing in to Antigravity in a sheet', () => {
  it('offers both ways, starts neither by itself, and goes once a key is stored', async () => {
    const onDone = vi.fn();
    const { sheet, user, call } = await openFor('signedOut', { onDone });
    expect(call.mock.calls.some(([method]) => method === 'provider.signIn')).toBe(false);
    await user.click(sheet.getByRole('button', { name: '貼上金鑰' }));
    await user.type(await sheet.findByLabelText('API 金鑰'), 'made-up-key{Enter}');
    expect(await sheet.findByText('金鑰已儲存')).toBeVisible();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 3000 });
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it('says who it is once a Google account is in', async () => {
    const { sheet, user } = await openFor('signedOut');
    await user.click(sheet.getByRole('button', { name: /^Google 帳號/ }));
    await user.click(await sheet.findByRole('button', { name: '知道了，繼續登入' }));
    expect(await sheet.findByText('登入好了')).toBeVisible();
    expect(sheet.getByText('dev@example.com')).toBeVisible();
  });

  it('takes whoever’s key was refused right to the field, and goes once there is another', async () => {
    const onDone = vi.fn();
    const { sheet, user } = await openFor('keyRefused', { way: 'key', onDone });
    const field = await sheet.findByLabelText('API 金鑰');
    await waitFor(() => expect(field).toHaveFocus());
    await user.type(field, 'another-made-up-key{Enter}');
    expect(await sheet.findByText('金鑰已儲存')).toBeVisible();
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it('stays while nothing came of another way, though a key is stored', async () => {
    const onDone = vi.fn();
    const { sheet, user } = await openFor('keyRefused', { way: 'key', onDone, end: 'waits' });
    await user.click(await sheet.findByRole('button', { name: '改用 Google 帳號…' }));
    await user.click(await sheet.findByRole('button', { name: '知道了，繼續登入' }));
    await sheet.findByRole('list', { name: '登入進度' });
    await user.click(sheet.getByRole('button', { name: '取消' }));
    expect(await sheet.findByRole('button', { name: '更換金鑰' })).toBeVisible();
    expect(sheet.queryByText('金鑰已儲存')).toBeNull();
    expect(onDone).not.toHaveBeenCalled();
  });

  it('stays when a key could not be stored and is put aside', async () => {
    const onDone = vi.fn();
    const { sheet, user } = await openFor('keyRefused', { way: 'key', onDone, end: 'keyNotSaved' });
    await user.type(await sheet.findByLabelText('API 金鑰'), 'another-made-up-key{Enter}');
    expect(await sheet.findByText('金鑰沒有儲存')).toBeVisible();
    await user.click(sheet.getByRole('button', { name: '取消' }));
    expect(await sheet.findByRole('button', { name: '更換金鑰' })).toBeVisible();
    expect(sheet.queryByText('金鑰已儲存')).toBeNull();
    expect(onDone).not.toHaveBeenCalled();
  });

  it('says that it stopped where it ends without a word, and starts over', async () => {
    const { sheet, user, connection } = await openFor('browserSignIn', { end: 'waits' });
    await sheet.findByRole('list', { name: '登入進度' });
    connection.scenarios.agy.play(2, 'signedOut');
    const notice = within(await sheet.findByRole('alert'));
    expect(notice.getByText('登入停了')).toBeVisible();
    await user.click(notice.getByRole('button', { name: '再登入一次' }));
    expect(await sheet.findByRole('list', { name: '登入進度' })).toBeVisible();
  });
});

describe('the notice on an account’s card', () => {
  it('leads to signing in again, where that has ended', async () => {
    const { sheet } = await openFor('ended', { by: '登入 Antigravity' });
    expect(sheet.getByRole('button', { name: '重新登入…' })).toBeVisible();
  });

  it('leads to the key’s field, where the key was refused', async () => {
    const { sheet } = await openFor('keyRefused', { by: '更換金鑰' });
    await waitFor(() => expect(sheet.getByLabelText('API 金鑰')).toHaveFocus());
  });
});
