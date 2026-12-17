import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { MOCK_GRANT_ENDS, type MockGrantEnd } from '@/ipc/mock/grantSamples';
import type { MockGrantScenario } from '@/ipc/mock/grants';
import type { PluginGrantRecord } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { GrantSettings } from './GrantSettings';
import { grantConnection } from './grantTestKit';

const NOW = Date.parse('2026-12-15T14:00:00Z');
const MINUTE = 60_000;

function record(fields: Partial<PluginGrantRecord>): PluginGrantRecord {
  const at = (milliseconds: number) => new Date(NOW + milliseconds).toISOString();
  return {
    id: 'r1',
    plugin: 'p',
    slug: 'p',
    name: '並肩工作',
    peerLabel: 'Mia Chen',
    requestedAt: at(0),
    allowedAt: at(10_000),
    startedAt: at(20_000),
    endedAt: at(20_000 + 12 * MINUTE),
    reason: 'byPerson',
    connections: 1,
    refused: [],
    ...fields,
  };
}

function setup(scenario: MockGrantScenario, records?: PluginGrantRecord[]) {
  const { connection, sent } = grantConnection(
    records ? { 'plugin.grantLog': () => Promise.resolve(records) } : {},
  );
  connection.scenarios.grants(scenario);
  return { ...renderWithProviders(<GrantSettings />, { connection }), sent };
}

const rows = async () => {
  await screen.findAllByRole('listitem');
  return screen.getAllByRole('button', { expanded: false });
};

describe('GrantSettings', () => {
  it('lists every way a session ends, newest first, each in words', async () => {
    const reasons: Record<MockGrantEnd, string> = {
      refused: '你拒絕了',
      unanswered: '沒有人回答，自動拒絕',
      unused: '對方一直沒有連上',
      byPlugin: '插件結束了這次授權',
      byPerson: '你斷開了連線',
      timeLimit: '到達時間上限',
      failed: '沒有建立連線',
      pluginStopped: '插件停止執行',
      pluginUpdated: '插件更新了',
      pluginDisabled: '插件被關閉',
      pluginRemoved: '插件被移除',
      pluginBlocked: '插件被官方停用',
      signedOut: '會員登出了',
      appClosed: 'Claude Manager 關閉了',
      daemonStopped: '背景服務停止或重新啟動',
    };
    const { unmount } = setup('log');
    const texts = (await rows()).map((row) => row.textContent ?? '');
    expect(texts).toHaveLength(MOCK_GRANT_ENDS.length);
    for (const reason of MOCK_GRANT_ENDS) {
      expect(texts.filter((text) => text.includes(reasons[reason]))).toHaveLength(1);
    }
    expect(texts[0]).toContain('Mia Chen');
    expect(texts[0]).toContain('並肩工作 · 47 分鐘 · 你斷開了連線 · 擋下 3 次操作');
    unmount();
  });

  it('opens a session to its steps and what was blocked, by name and number', async () => {
    const { user, unmount } = setup('none', [
      record({
        refused: [
          { method: 'instance.delete', count: 2 },
          { method: 'plugin.*', count: 1 },
          { method: 'future.thing', count: 4 },
        ],
      }),
    ]);
    const [row] = await rows();
    if (!row) throw new Error('no row');
    await user.click(row);
    const item = row.closest('li') as HTMLElement;
    const steps = within(item)
      .getAllByRole('listitem')
      .map((step) => step.textContent ?? '');
    expect(steps.slice(0, 4).map((step) => step.replace(/[上下]午.*/, ''))).toEqual([
      '提出申請',
      '你允許了',
      '對方連上',
      '你斷開了連線',
    ]);
    expect(steps.slice(4)).toEqual([
      '刪除帳號instance.delete2 次',
      '管理插件plugin.*1 次',
      'future.thing4 次',
    ]);
    unmount();
  });

  it('says only that it ended for a reason newer than this app', async () => {
    const { unmount } = setup('none', [
      record({ reason: 'other' }),
      record({ id: 'r2', allowedAt: undefined, startedAt: undefined, reason: 'byPlugin' }),
    ]);
    const texts = (await rows()).map((row) => row.textContent ?? '');
    expect(texts[0]).toContain('12 分鐘 · 已結束');
    // Taken back before it was answered, so there was no session to end.
    expect(texts[1]).toContain('插件收回了申請');
    unmount();
  });

  it('shows the session under way above the rest, and ends it', async () => {
    const { user, sent, unmount } = setup('active');
    const now = await screen.findByRole('list', { name: '現在' });
    expect(now).toHaveTextContent(/並肩工作 · 進行中 · 00:1[23]:\d\d · 擋下 2 次操作/);
    expect(screen.getByRole('list', { name: '以前' })).not.toHaveTextContent('進行中');
    await user.click(within(now).getByRole('button', { name: '斷開' }));
    expect(sent('plugin.grantEnd')).toEqual([{ grant: 'grant-1' }]);
    await waitFor(() => expect(screen.queryByRole('list', { name: '現在' })).toBeNull());
    expect((await rows())[0]).toHaveTextContent('你斷開了連線');
    unmount();
  });

  it('takes back one nobody connected to yet', async () => {
    const { user, sent, connection, unmount } = setup('waiting');
    const now = await screen.findByRole('list', { name: '現在' });
    expect(now).toHaveTextContent('並肩工作 · 等對方連上');
    await user.click(within(now).getByRole('button', { name: '收回' }));
    expect(sent('plugin.grantEnd')).toEqual([{ grant: 'grant-1' }]);
    await waitFor(() => expect(screen.queryByRole('list', { name: '現在' })).toBeNull());
    expect((await rows())[0]).toHaveTextContent('並肩工作 · 你收回了授權');

    act(() => connection.scenarios.grants('away'));
    expect(await screen.findByRole('list', { name: '現在' })).toHaveTextContent('對方暫時斷線');
    unmount();
  });

  it('shows the first twenty, and all of them on request', async () => {
    const { user, unmount } = setup(
      'none',
      Array.from({ length: 33 }, (_, index) => record({ id: `r${index}` })),
    );
    expect(await rows()).toHaveLength(20);
    await user.click(screen.getByRole('button', { name: '顯示全部 33 筆' }));
    expect(await rows()).toHaveLength(33);
    unmount();
  });

  it('says there is nothing yet', async () => {
    const { unmount } = setup('none');
    expect(await screen.findByRole('heading', { name: '還沒有紀錄' })).toBeInTheDocument();
    unmount();
  });

  it('says when the records cannot be read, and reads them again', async () => {
    const locked = new DaemonError(apiError('internal', 'locked'));
    let isLocked = true;
    const { connection } = grantConnection({
      'plugin.grantLog': () => (isLocked ? Promise.reject(locked) : Promise.resolve([record({})])),
    });
    const view = renderWithProviders(<GrantSettings />, { connection });
    const { user, queryClient, unmount } = view;
    // It is read once more as soon as the background service is there.
    await waitFor(() => {
      expect(queryClient.isFetching()).toBe(0);
      expect(screen.getByText('無法讀取授權紀錄')).toBeInTheDocument();
    });
    isLocked = false;
    await user.click(screen.getByRole('button', { name: '重試' }));
    expect(await rows()).toHaveLength(1);
    unmount();
  });
});
