import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { DeveloperSettings } from '../DeveloperSettings';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

/** A developer, and their keys, as the address says: `?dev=` and `?devKeys=`. */
function setup(query = '?dev=off') {
  window.history.replaceState(null, '', `/${query}`);
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client) as Call;
  const calls: { method: MethodName; params: unknown }[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation((async (method, params) => {
    calls.push({ method, params });
    return original(method, params);
  }) as typeof connection.client.call);
  const sent = (method: MethodName) =>
    calls.filter((entry) => entry.method === method).map((entry) => entry.params);
  return { ...renderWithProviders(<DeveloperSettings />, { connection }), sent };
}

/** The list once the store's answer is in it, past the placeholders that stand in for it. */
async function keyList() {
  const list = await screen.findByRole('list', { name: '開發者金鑰' });
  await waitFor(() => expect(within(list).getAllByRole('listitem').length).toBeGreaterThan(0));
  return list;
}

async function keyRow(name: string) {
  const rows = within(await keyList()).getAllByRole('listitem');
  const row = rows.find((item) => within(item).queryByText(name, { selector: '[title]' }));
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

beforeEach(() => toastQueue.clear());

afterEach(() => {
  window.history.replaceState(null, '', '/');
});

describe('開發者金鑰', () => {
  it('lists the keys newest first, revoked and expired ones too', async () => {
    const { unmount } = setup();
    const list = await keyList();
    const names = within(list)
      .getAllByRole('listitem')
      .map((row) => row.querySelector('[title]')?.textContent);
    expect(names).toEqual(['MacBook 上的 Claude Code', 'CI 自動發布', '舊筆電', '看數據用']);

    const first = await keyRow('MacBook 上的 Claude Code');
    expect(within(first).getByText('可用')).toBeVisible();
    expect(within(first).getByText('cmdk_7Hq2Lx…')).toBeVisible();
    expect(within(first).getByText(/管理插件、回覆評論、查看數據/)).toBeVisible();
    expect(within(first).getByText(/小時前用過/)).toBeVisible();
    expect(within(await keyRow('CI 自動發布')).getByText(/還沒用過/)).toBeVisible();

    const revoked = await keyRow('舊筆電');
    expect(within(revoked).getByText('已撤銷')).toBeVisible();
    expect(within(revoked).getByText(/撤銷 ·/)).toBeVisible();
    expect(within(revoked).queryByRole('button')).toBeNull();
    const expired = await keyRow('看數據用');
    expect(within(expired).getByText('已過期')).toBeVisible();
    expect(within(expired).queryByRole('button')).toBeNull();
    expect(screen.getByText('同時最多可以有 10 把可用的金鑰。')).toBeVisible();
    unmount();
  });

  it('shows a new key once, and nowhere once its sheet is closed', async () => {
    const { user, sent, queryClient, unmount } = setup();
    await keyList();
    await user.click(screen.getByRole('button', { name: '建立金鑰…' }));
    const sheet = await screen.findByRole('dialog', { name: '建立開發者金鑰' });
    const create = within(sheet).getByRole('button', { name: '建立金鑰' });
    expect(create).toBeDisabled();

    await user.type(within(sheet).getByRole('textbox', { name: '名稱' }), '公司電腦');
    await user.click(within(sheet).getByRole('checkbox', { name: /發布與管理插件/ }));
    await user.click(within(sheet).getByRole('radio', { name: '30 天' }));
    expect(within(sheet).getByText(/^到期日：/)).toBeVisible();
    await user.click(create);

    const shown = await within(sheet).findByText(/^cmdk_/, { selector: 'code' });
    const secret = shown.textContent ?? '';
    expect(secret.length).toBeGreaterThan(20);
    expect(within(sheet).getByRole('heading', { name: '金鑰已建立' })).toBeVisible();
    expect(within(sheet).getByText('這是唯一一次能看到這把金鑰')).toBeVisible();
    expect(within(sheet).getByText(/不要放進專案的/)).toBeVisible();
    expect(within(sheet).getByText('.mcp.json', { selector: 'code' })).toBeVisible();
    expect(sent('developer.createKey')).toEqual([
      { name: '公司電腦', scopes: ['plugins:write'], expiresInDays: 30 },
    ]);
    // Only what the store lists reaches the caches: never the key itself.
    const cached = JSON.stringify([
      queryClient
        .getQueryCache()
        .getAll()
        .map((query) => query.state.data),
      queryClient
        .getMutationCache()
        .getAll()
        .map((mutation) => mutation.state),
    ]);
    expect(cached).toContain('公司電腦');
    expect(cached).not.toContain(secret);

    await user.click(within(sheet).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(document.body.innerHTML).not.toContain(secret);
    const row = await keyRow('公司電腦');
    expect(within(row).getByText(`${secret.slice(0, 11)}…`)).toBeVisible();
    expect(within(row).getByText('可用')).toBeVisible();
    unmount();
  });

  it('revokes a key after naming it, and keeps it listed as revoked', async () => {
    const { user, sent, unmount } = setup();
    const row = await keyRow('MacBook 上的 Claude Code');
    await user.click(
      within(row).getByRole('button', { name: '撤銷「MacBook 上的 Claude Code」…' }),
    );
    const dialog = await screen.findByRole('alertdialog', {
      name: '撤銷「MacBook 上的 Claude Code」？',
    });
    expect(within(dialog).getByText('cmdk_7Hq2Lx…')).toBeVisible();
    await waitFor(() => expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus());
    await user.click(within(dialog).getByRole('button', { name: '撤銷' }));

    await waitFor(() =>
      expect(
        screen.queryByRole('alertdialog', { name: '撤銷「MacBook 上的 Claude Code」？' }),
      ).toBeNull(),
    );
    expect(sent('developer.revokeKey')).toEqual([{ id: expect.any(String) }]);
    const revoked = await keyRow('MacBook 上的 Claude Code');
    expect(within(revoked).getByText('已撤銷')).toBeVisible();
    expect(within(revoked).queryByRole('button')).toBeNull();
    expect(await screen.findByText('已撤銷「MacBook 上的 Claude Code」')).toBeVisible();
    unmount();
  });

  it('a suspended developer sees and revokes keys but makes none', async () => {
    const { unmount } = setup('?dev=suspended');
    await keyList();
    expect(screen.getByRole('button', { name: '建立金鑰…' })).toBeDisabled();
    expect(
      screen.getByText('開發者身分停權期間不能建立金鑰；現有的金鑰仍可查看和撤銷。'),
    ).toBeVisible();
    const row = await keyRow('MacBook 上的 Claude Code');
    expect(within(row).getByRole('button', { name: /^撤銷/ })).toBeEnabled();
    unmount();
  });

  it('at the limit, asks to revoke one before making another', async () => {
    const { unmount } = setup('?dev=off&devKeys=full');
    const rows = within(await keyList()).getAllByRole('listitem');
    expect(rows).toHaveLength(10);
    expect(screen.getByRole('button', { name: '建立金鑰…' })).toBeDisabled();
    expect(screen.getByText('已經有 10 把可用的金鑰，撤銷一把不用的才能再建立。')).toBeVisible();
    unmount();
  });

  it('with no keys yet, says what one is for', async () => {
    const { user, unmount } = setup('?dev=off&devKeys=empty');
    expect(await screen.findByRole('heading', { name: '還沒有開發者金鑰' })).toBeVisible();
    await user.click(screen.getByRole('button', { name: '建立金鑰…' }));
    expect(await screen.findByRole('dialog', { name: '建立開發者金鑰' })).toBeVisible();
    unmount();
  });
});
