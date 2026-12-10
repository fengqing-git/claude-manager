import { screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import type { MockRemoteScenario } from '@/ipc/mock/remote';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { PhoneRemoteSettings } from './PhoneRemoteSettings';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

/** The settings page on a mock, and the `remote.phoneSet` calls it made. */
function setup(scenario: MockRemoteScenario = 'connected') {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.phoneRemote(scenario);
  const original = connection.client.call.bind(connection.client) as Call;
  const changes: unknown[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation((async (method, params) => {
    if (method === 'remote.phoneSet') changes.push(params);
    return original(method, params);
  }) as typeof connection.client.call);
  return { ...renderWithProviders(<PhoneRemoteSettings />, { connection }), connection, changes };
}

async function openSheet(user: ReturnType<typeof setup>['user'], name: string) {
  await user.click(await screen.findByRole('button', { name }));
  return screen.findByRole('dialog');
}

/** Full access through its own dialog, as the person would turn it on first. */
async function giveFullAccess(user: ReturnType<typeof setup>['user'], sheet: HTMLElement) {
  const fullAccess = within(sheet).getByRole('switch', { name: '使用完整訪問權限' });
  await user.click(fullAccess);
  const confirm = await screen.findByRole('alertdialog');
  await user.click(within(confirm).getByRole('button', { name: '開啟完整訪問權限' }));
  await waitFor(() => expect(fullAccess).toBeChecked());
  await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
}

describe('設定 › 手機: 使用終端機', () => {
  beforeEach(() => toastQueue.clear());

  it('stays off and says why while full access is off', async () => {
    const { user, unmount } = setup();
    const sheet = await openSheet(user, 'Zoe 的 iPhone');
    const terminal = within(sheet).getByRole('switch', { name: '使用終端機' });
    expect(terminal).not.toBeChecked();
    expect(terminal).toBeDisabled();
    expect(terminal).toHaveAccessibleDescription(
      expect.stringContaining('終端機可以做的事比完整訪問權限更多，要先打開「使用完整訪問權限」。'),
    );
    expect(terminal).toHaveAccessibleDescription(
      expect.stringContaining('每次打開都要在手機上用 Face\u00a0ID、指紋或手機密碼確認。'),
    );
    unmount();
  });

  it('asks the phone’s app to update first when it never asked for the terminal', async () => {
    const { user, unmount } = setup();
    const sheet = await openSheet(user, '工作用 Android');
    await giveFullAccess(user, sheet);
    const terminal = within(sheet).getByRole('switch', { name: '使用終端機' });
    expect(terminal).toBeDisabled();
    expect(terminal).toHaveAccessibleDescription(
      expect.stringContaining('這支手機的 App 要更新才能用終端機。'),
    );
    unmount();
  });

  it('says what the terminal lets the phone do, and turns on once the system verified the person', async () => {
    const { user, connection, changes, unmount } = setup();
    const sheet = await openSheet(user, 'Zoe 的 iPhone');
    await giveFullAccess(user, sheet);
    const terminal = within(sheet).getByRole('switch', { name: '使用終端機' });
    expect(terminal).toBeEnabled();

    await user.click(terminal);
    let confirm = await screen.findByRole('alertdialog', {
      name: '要讓「Zoe 的 iPhone」使用終端機嗎？',
    });
    const points = within(confirm)
      .getAllByRole('listitem')
      .map((item) => item.textContent);
    expect(points).toEqual([
      '看到並操作這台電腦上同一個終端機：按鍵、整段送出文字。',
      '可以執行任何指令，也能切到略過權限的模式。',
      '每次打開都要在手機上用 Face\u00a0ID、指紋或手機密碼確認。',
      '不會改變這台電腦上終端機的大小。',
    ]);
    expect(within(confirm).getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(within(confirm).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(terminal).not.toBeChecked();

    connection.scenarios.presenceAnswers('cancelled');
    await user.click(terminal);
    confirm = await screen.findByRole('alertdialog');
    const allow = within(confirm).getByRole('button', { name: '開啟終端機' });
    await user.click(allow);
    expect(await within(confirm).findByText('已取消驗證，沒有做任何更改')).toBeInTheDocument();
    expect(within(confirm).getByText('要開啟，再按一次「開啟終端機」。')).toBeInTheDocument();
    expect(terminal).not.toBeChecked();

    connection.scenarios.presenceAnswers('verified');
    await user.click(allow);
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    await waitFor(() => expect(terminal).toBeChecked());
    expect(changes.at(-1)).toEqual({ phone: expect.any(String), canUseTerminal: true });
    const status = await connection.client.call('remote.status', null);
    expect(status.phones[0]?.canUseTerminal).toBe(true);
    unmount();
  });

  it('says so when the terminal was allowed without the system verifying the person', async () => {
    const { user, connection, unmount } = setup();
    const sheet = await openSheet(user, 'Zoe 的 iPhone');
    await giveFullAccess(user, sheet);
    connection.scenarios.presenceAnswers('unavailable');
    await user.click(within(sheet).getByRole('switch', { name: '使用終端機' }));
    const confirm = await screen.findByRole('alertdialog');
    await user.click(within(confirm).getByRole('button', { name: '開啟終端機' }));
    expect(await screen.findByText('已讓「Zoe 的 iPhone」使用終端機')).toBeInTheDocument();
    unmount();
  });

  it('goes off with full access, and turns off at once without asking', async () => {
    const { user, changes, unmount } = setup('limitReached');
    const sheet = await openSheet(user, '測試機');
    const fullAccess = within(sheet).getByRole('switch', { name: '使用完整訪問權限' });
    const terminal = within(sheet).getByRole('switch', { name: '使用終端機' });
    expect(terminal).toBeChecked();

    await user.click(fullAccess);
    await waitFor(() => expect(terminal).not.toBeChecked());
    expect(await screen.findByText('也關掉了「使用終端機」')).toBeInTheDocument();
    expect(screen.getByText('終端機要先開著「使用完整訪問權限」。')).toBeInTheDocument();
    expect(screen.queryByText('要讓「測試機」使用完整訪問權限嗎？')).toBeNull();
    expect(changes).toEqual([{ phone: expect.any(String), canUseFullAccess: false }]);
    unmount();
  });

  it('turns the terminal off alone and says nothing more', async () => {
    const { user, changes, unmount } = setup('limitReached');
    const sheet = await openSheet(user, '測試機');
    const terminal = within(sheet).getByRole('switch', { name: '使用終端機' });
    await user.click(terminal);
    await waitFor(() => expect(terminal).not.toBeChecked());
    expect(within(sheet).getByRole('switch', { name: '使用完整訪問權限' })).toBeChecked();
    expect(changes).toEqual([{ phone: expect.any(String), canUseTerminal: false }]);
    expect(screen.queryByText(/也關掉了/)).toBeNull();
    unmount();
  });

  it('names what the phone did in the terminal among what it did lately', async () => {
    const { user, unmount } = setup();
    const sheet = await openSheet(user, 'Zoe 的 iPhone');
    const activity = await within(sheet).findByRole('region', { name: '最近的操作' });
    await user.click(await within(activity).findByRole('button', { name: /^顯示全部/ }));
    for (const label of [
      '打開終端機',
      '在終端機按鍵',
      '送出文字到終端機',
      '在終端機中斷執行',
      '關閉終端機',
    ]) {
      expect(within(activity).getByText(label)).toBeInTheDocument();
    }
    unmount();
  });

  it('lists a phone that may use the terminal as such', async () => {
    const { unmount } = setup('limitReached');
    const list = await screen.findByRole('list', { name: '已加入的手機' });
    expect(
      within(list).getByText(
        (_content, element) =>
          element?.textContent === '完整訪問權限與終端機、可啟停帳號' &&
          element.getAttribute('data-level') === 'terminal',
      ),
    ).toBeInTheDocument();
    unmount();
  });
});
