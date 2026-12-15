import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { currentLanguage, languageTag } from '@/i18n';
import { DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import type { ApiError, DevStatus } from '@/ipc/types';
import { formatDateTime } from '@/lib/format';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { DeveloperSettings } from '../DeveloperSettings';
import { devKeys } from '../devKeys';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

/**
 * The mock reads where an application stands from the address, as the browser preview does;
 * `refuse` answers one method with the store's refusal instead.
 */
function setup(
  query = '',
  {
    signedOut = false,
    refuse = {},
  }: { signedOut?: boolean; refuse?: Partial<Record<MethodName, ApiError>> } = {},
) {
  window.history.replaceState(null, '', `/${query}`);
  const connection = createMockConnection({ live: false, latency: 0 });
  if (signedOut) connection.scenarios.auth('signedOut');
  const original = connection.client.call.bind(connection.client) as Call;
  const calls: { method: MethodName; params: unknown }[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation((async (method, params) => {
    calls.push({ method, params });
    const refusal = refuse[method];
    if (refusal) throw new DaemonError(refusal);
    return original(method, params);
  }) as typeof connection.client.call);
  const sent = (method: MethodName) =>
    calls.filter((entry) => entry.method === method).map((entry) => entry.params);
  const view = renderWithProviders(<DeveloperSettings />, { connection });
  return { ...view, sent, original };
}

const at = (timestamp: string) => formatDateTime(timestamp, languageTag(currentLanguage()));

function applyGroup() {
  return screen.getByRole('region', { name: '申請成為開發者' });
}

beforeEach(() => toastQueue.clear());

afterEach(() => {
  window.history.replaceState(null, '', '/');
});

describe('申請成為開發者', () => {
  it('never applied: a form that sends once every answer fits', async () => {
    const { user, sent, unmount } = setup();
    const name = await screen.findByRole('textbox', { name: '顯示名稱' });
    const send = screen.getByRole('button', { name: '送出申請' });
    expect(send).toBeDisabled();
    expect(screen.getByText('填好顯示名稱、聯絡方式和申請原因，就能送出。')).toBeVisible();
    // Developer mode isn't this member's yet, so its switch isn't in the way.
    expect(screen.queryByRole('switch', { name: '開發者模式' })).toBeNull();

    await user.type(name, 'x'.repeat(41));
    expect(within(applyGroup()).getByText('41／40')).toBeVisible();
    expect(screen.getByText('最多 40 個字')).toBeVisible();
    await user.clear(name);
    await user.type(name, '  Mina Chen  ');
    await user.type(screen.getByRole('textbox', { name: '聯絡方式' }), 'mina@example.com');
    await user.type(screen.getByRole('textbox', { name: '申請原因' }), '想做一個整理對話的插件。');
    expect(send).toBeEnabled();
    expect(screen.getByText(/送出後由商店的工作人員審核/)).toBeVisible();

    await user.click(send);
    expect(await screen.findByRole('heading', { name: '申請審核中' })).toBeVisible();
    expect(sent('developer.apply')).toEqual([
      {
        displayName: 'Mina Chen',
        contact: 'mina@example.com',
        portfolio: null,
        reason: '想做一個整理對話的插件。',
      },
    ]);
    expect(within(applyGroup()).getByText('mina@example.com')).toBeVisible();
    expect(screen.queryByRole('textbox', { name: '顯示名稱' })).toBeNull();
    unmount();
  });

  it('says beside its field what the store refused', async () => {
    const { user, unmount } = setup();
    await user.type(await screen.findByRole('textbox', { name: '顯示名稱' }), 'Mina');
    // A control character in a one-line answer gets past the form, not past the daemon.
    await user.click(screen.getByRole('textbox', { name: '聯絡方式' }));
    await user.paste('mina\u0007@example.com');
    await user.type(screen.getByRole('textbox', { name: '申請原因' }), '想做插件。');
    await user.click(screen.getByRole('button', { name: '送出申請' }));
    expect(await screen.findByText('商店不接受這個內容，請修改後再送出')).toBeVisible();
    expect(screen.getByRole('textbox', { name: '聯絡方式' })).toHaveAttribute(
      'aria-invalid',
      'true',
    );
    unmount();
  });

  it('past the daily limit, says when another can go out', async () => {
    const { user, unmount } = setup('', {
      refuse: {
        'developer.apply': {
          code: 'rate_limited',
          message: 'too many applications today',
          params: { retryAfter: '50000' },
        },
      },
    });
    await user.type(await screen.findByRole('textbox', { name: '顯示名稱' }), 'Mina');
    await user.type(screen.getByRole('textbox', { name: '聯絡方式' }), 'mina@example.com');
    await user.type(screen.getByRole('textbox', { name: '申請原因' }), '想做插件。');
    await user.click(screen.getByRole('button', { name: '送出申請' }));
    expect(await screen.findByText('嘗試次數太多')).toBeVisible();
    expect(
      screen.getByText('一天最多可以送出 5 次申請。13 小時 53 分後就能再送出。'),
    ).toBeVisible();
    expect(screen.getByRole('textbox', { name: '顯示名稱' })).toHaveValue('Mina');
    unmount();
  });

  it('pending: when it was sent and what was sent, read again on coming back', async () => {
    const { sent, original, unmount } = setup('?apply=pending');
    expect(await screen.findByRole('heading', { name: '申請審核中' })).toBeVisible();
    const state = (await original('developer.application', null)) as {
      application: { createdAt: string };
    };
    expect(
      screen.getByText(`${at(state.application.createdAt)} 送出。審核有結果後，這裡會自動更新。`),
    ).toBeVisible();
    expect(within(applyGroup()).getByText('zoe@example.com')).toBeVisible();
    expect(within(applyGroup()).getByText('https://zoe-lin.example.com/')).toBeVisible();

    const before = sent('developer.application').length;
    window.dispatchEvent(new Event('focus'));
    await waitFor(() => expect(sent('developer.application').length).toBe(before + 1));
    unmount();
  });

  it('rejected: the staff’s note, then applying again with what was sent', async () => {
    const { user, sent, unmount } = setup('?apply=rejected');
    expect(await screen.findByRole('heading', { name: '這次的申請沒有通過' })).toBeVisible();
    expect(screen.getByText('工作人員的說明')).toBeVisible();
    expect(screen.getByText(/目前看不到你做過的作品/)).toBeVisible();
    expect(screen.getByText('隨時可以再申請一次，一天最多 5 次。')).toBeVisible();

    await user.click(screen.getByRole('button', { name: '再申請一次' }));
    const name = await screen.findByRole('textbox', { name: '顯示名稱' });
    expect(name).toHaveValue('Zoe Lin');
    await waitFor(() => expect(name).toHaveFocus());
    expect(screen.queryByRole('button', { name: '再申請一次' })).toBeNull();

    await user.click(screen.getByRole('button', { name: '送出申請' }));
    expect(await screen.findByRole('heading', { name: '申請審核中' })).toBeVisible();
    expect(sent('developer.apply')).toHaveLength(1);
    unmount();
  });

  it('rejected: cancelling puts the button that applies again back', async () => {
    const { user, unmount } = setup('?apply=rejected');
    await user.click(await screen.findByRole('button', { name: '再申請一次' }));
    await user.click(await screen.findByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.getByRole('button', { name: '再申請一次' })).toHaveFocus());
    unmount();
  });

  it('approved: says it is updating, until developer mode hears it', async () => {
    const { queryClient, unmount } = setup('?apply=approved');
    expect(await screen.findByRole('heading', { name: '申請通過了' })).toBeVisible();
    expect(screen.getByText('正在更新你的開發者身分…')).toBeVisible();
    expect(screen.queryByRole('textbox', { name: '顯示名稱' })).toBeNull();

    // As `plugin.devChanged` does once the daemon asked the store again.
    const status = queryClient.getQueryData<DevStatus>(devKeys.status);
    if (!status) throw new Error('no developer mode status');
    queryClient.setQueryData<DevStatus>(devKeys.status, {
      ...status,
      access: 'developer',
      tier: 'regular',
    });
    expect(await screen.findByRole('switch', { name: '開發者模式' })).toBeVisible();
    expect(await screen.findByRole('region', { name: '開發者金鑰' })).toBeVisible();
    expect(screen.queryByRole('region', { name: '申請成為開發者' })).toBeNull();
    unmount();
  });

  it('signed out: asks to sign in first, and asks the store nothing', async () => {
    const { sent, unmount } = setup('', { signedOut: true });
    expect(await screen.findByRole('heading', { name: '登入會員後才能使用' })).toBeVisible();
    expect(screen.getByRole('button', { name: '重試' })).toBeVisible();
    expect(screen.queryByRole('region', { name: '申請成為開發者' })).toBeNull();
    expect(sent('developer.application')).toEqual([]);
    unmount();
  });
});
