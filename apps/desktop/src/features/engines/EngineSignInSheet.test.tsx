import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { type EngineSignInRequest, useDialogs } from '@/app/dialogs';
import { createMockConnection } from '@/ipc/mock';
import type { MockAuthorizationEnd, MockEngineCase } from '@/ipc/mock/engines';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';

type SignInRequest = Omit<EngineSignInRequest, 'instanceId'>;

function Opener({ request }: { request: SignInRequest }) {
  const { open } = useDialogs();
  return (
    <button
      type="button"
      onClick={() => open({ kind: 'engineSignIn', instanceId: ids.personal, ...request })}
    >
      開始
    </button>
  );
}

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
});

/** Opens the sheet, up to where somebody has to agree on the page. */
async function openFor(which: MockEngineCase, request: SignInRequest, end: MockAuthorizationEnd) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.engines(2, which);
  connection.scenarios.authorizationEnds(end);
  const { user, unmount } = renderWithProviders(<Opener request={request} />, { connection });
  dispose = unmount;
  await user.click(await screen.findByRole('button', { name: '開始' }));
  const sheet = within(await screen.findByRole('dialog'));
  const code = await sheet.findByRole('textbox', { name: '驗證碼' });
  return { sheet, agree: () => user.type(code, 'code{Enter}') };
}

describe('signing in to an engine in a sheet', () => {
  it('is heard once when it went well, and goes by itself', async () => {
    const onDone = vi.fn();
    const { sheet, agree } = await openFor('desktopOnly', { engine: 'desktop', onDone }, 'done');
    await agree();
    expect(await sheet.findByText('授權好了')).toBeVisible();
    expect(onDone).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 3000 });
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['nobody', false, '登入 CLI', '在帳號的 Chrome 登入並同意', '沒能登入', '再登入一次'],
    [
      'offerUnnamed',
      true,
      '授權 Personal 的對話',
      '在帳號的 Chrome 按同意',
      '沒能完成授權',
      '再授權一次',
    ],
  ] as const)(
    'calls it what it was asked for as, however it goes (%s)',
    async (which, isUnnamed, title, step, failed, again) => {
      const { sheet, agree } = await openFor(which, { engine: 'cli', isUnnamed }, 'failed');
      expect(sheet.getByRole('heading', { name: title })).toBeVisible();
      expect(sheet.getByText(step)).toBeVisible();
      const whom = '在授權頁確認是哪個帳號，再同意。';
      expect(sheet.queryAllByText(whom)).toHaveLength(isUnnamed ? 1 : 0);
      await agree();
      expect(await sheet.findByText(failed)).toBeVisible();
      expect(sheet.queryByText(whom)).toBeNull();
      expect(sheet.getByRole('button', { name: again })).toBeVisible();
    },
  );
});
