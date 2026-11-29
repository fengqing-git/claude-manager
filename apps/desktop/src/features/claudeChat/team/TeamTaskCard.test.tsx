import { screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import type { TeamJob } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ToolItem } from '../chatModel';
import { TeamTaskCard } from './TeamTaskCard';

const INPUT = {
  account: 'Personal',
  title: '修正登入頁的表單驗證',
  task: '檢查 email 格式與密碼長度。',
};

function delegateCall(job: string | null, patch: Partial<ToolItem> = {}): ToolItem {
  return {
    kind: 'tool',
    id: `call-${job ?? 'none'}`,
    tool: 'mcp__team__delegate',
    input: INPUT,
    state: 'done',
    output: job
      ? `{"job":"${job}","helper":"Personal","branch":"cm/personal/${job}","state":"starting"}`
      : '',
    ...patch,
  };
}

function renderCard(tool: ToolItem) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = vi.spyOn(connection.client, 'call');
  const rendered = renderWithProviders(<TeamTaskCard tabId="tab-test" tool={tool} />, {
    connection,
  });
  return { ...rendered, call };
}

async function card(name: RegExp) {
  return screen.findByRole('article', { name });
}

describe('a task card', () => {
  it('names the helper and the task from the call before any answer', async () => {
    const { unmount } = renderCard(delegateCall(null, { state: 'running' }));
    const view = await card(/派工給 Personal：修正登入頁的表單驗證/);
    expect(within(view).getByText('正在交給 Personal…')).toBeVisible();
    expect(within(view).getByText('準備中')).toBeVisible();
    expect(within(view).queryByRole('button', { name: '暫停' })).toBeNull();
    unmount();
  });

  it('follows the task the answer names: state, model, latest step and its actions', async () => {
    const { user, call, unmount } = renderCard(delegateCall('t7k2a'));
    const view = await card(/修正登入頁的表單驗證/);
    expect(await within(view).findByText('進行中')).toBeVisible();
    expect(within(view).getByText('claude2')).toBeVisible();
    expect(within(view).getByText('正在編輯')).toBeVisible();
    expect(within(view).getByText('src/login/validate.ts')).toBeVisible();
    expect(within(view).getByText('模型：Sonnet 5.5，思考強度：高')).toBeInTheDocument();
    // The title opens the task on the 協作 page; its number is never shown.
    expect(
      within(view).getByRole('button', { name: '在協作頁開啟「修正登入頁的表單驗證」' }),
    ).toBeVisible();
    expect(within(view).queryByText(/T-\d{4}/)).toBeNull();
    expect(within(view).getByRole('button', { name: '在 Personal 開啟' })).toBeEnabled();

    await user.click(within(view).getByRole('button', { name: '暫停' }));
    expect(call).toHaveBeenCalledWith('team.pause', { job: 't7k2a' });
    expect(await within(view).findByText('正在暫停')).toBeVisible();
    // The mock stops at the end of the step a moment later; the card hears it as an event.
    const resume = await within(view).findByRole('button', { name: '繼續' }, { timeout: 3000 });
    expect(within(view).getByRole('status')).toHaveTextContent(
      'Personal 的「修正登入頁的表單驗證」：已暫停',
    );
    await user.click(resume);
    expect(call).toHaveBeenCalledWith('team.resume', { job: 't7k2a' });
    expect(await within(view).findByText('進行中')).toBeVisible();
    unmount();
  });

  it('follows a task handed out in a 桌面版 conversation the same way', async () => {
    const { unmount } = renderCard(
      delegateCall('t7k2a', { tool: 'mcp__plugin_cm-desktop_team__delegate' }),
    );
    const view = await card(/修正登入頁的表單驗證/);
    expect(await within(view).findByText('進行中')).toBeVisible();
    expect(within(view).getByRole('button', { name: /^在協作頁開啟「/ })).toBeVisible();
    expect(within(view).getByRole('button', { name: '暫停' })).toBeEnabled();
    unmount();
  });

  it('asks before cancelling, and offers nothing more once cancelled', async () => {
    const { user, call, unmount } = renderCard(delegateCall('t7k2a'));
    const view = await card(/修正登入頁的表單驗證/);
    await user.click(await within(view).findByRole('button', { name: '取消任務' }));
    const dialog = await screen.findByRole('alertdialog', {
      name: '要取消「修正登入頁的表單驗證」嗎？',
    });
    expect(within(dialog).getByRole('button', { name: '繼續進行' })).toHaveFocus();
    await user.click(within(dialog).getByRole('button', { name: '取消任務' }));
    expect(call).toHaveBeenCalledWith('team.cancel', { job: 't7k2a' });
    expect(await within(view).findByText('已取消')).toBeVisible();
    expect(within(view).queryByRole('button', { name: '暫停' })).toBeNull();
    expect(within(view).queryByRole('button', { name: '取消任務' })).toBeNull();
    // The cancel button had the focus back from the dialog; it goes to what is left.
    expect(within(view).getByRole('button', { name: '查看完整報告' })).toHaveFocus();
    unmount();
  });

  it('keeps the confirm dialog and its buttons in place while the task moves on', async () => {
    const { user, call, queryClient, unmount } = renderCard(delegateCall('t7k2a'));
    const view = await card(/修正登入頁的表單驗證/);
    await user.click(await within(view).findByRole('button', { name: '取消任務' }));
    const dialog = await screen.findByRole('alertdialog');
    const confirm = within(dialog).getByRole('button', { name: '取消任務' });
    for (const step of ['Read a.ts', 'mcp__host__run pnpm test']) {
      queryClient.setQueryData<TeamJob[]>(queryKeys.teamJobs, (jobs) =>
        jobs?.map((job) => (job.id === 't7k2a' ? { ...job, step } : job)),
      );
      expect(await within(view).findByText(step.split(' ').slice(1).join(' '))).toBeVisible();
    }
    expect(within(dialog).getByRole('button', { name: '取消任務' })).toBe(confirm);
    await user.click(confirm);
    expect(call).toHaveBeenCalledWith('team.cancel', { job: 't7k2a' });
    unmount();
  });

  it('shows the report, the branch and how much changed once the helper is done', async () => {
    const { unmount } = renderCard(delegateCall('t3q9b'));
    const view = await card(/修正登入頁的表單驗證|整理 API 文件/);
    expect(await within(view).findByText('已完成')).toBeVisible();
    expect(within(view).getByText('整理 API 文件')).toBeVisible();
    expect(within(view).getByText('cm/research/t3q9b')).toBeVisible();
    expect(within(view).getByText('變更了 3 個檔案')).toBeVisible();
    expect(within(view).getByRole('region', { name: '報告' })).toHaveTextContent('docs/api.md');
    expect(within(view).queryByRole('button', { name: '暫停' })).toBeNull();
    expect(within(view).queryByRole('button', { name: '取消任務' })).toBeNull();
    expect(within(view).getByRole('button', { name: '查看完整報告' })).toBeEnabled();
    expect(within(view).getByRole('button', { name: '請主帳號審查合併' })).toBeEnabled();
    expect(within(view).getByRole('button', { name: '回覆 Research' })).toBeEnabled();
    expect(within(view).getByRole('button', { name: '更多動作' })).toBeEnabled();
    unmount();
  });

  it('keeps up with the task when it changes elsewhere, as by the leader’s own tools', async () => {
    const { connection, unmount } = renderCard(delegateCall('t9m4c'));
    const view = await card(/升級圖表套件/);
    expect(await within(view).findByText('已暫停')).toBeVisible();
    expect(within(view).getByText(/^暫停時正在執行 pnpm build/)).toBeVisible();
    await connection.client.call('team.resume', { job: 't9m4c' });
    expect(await within(view).findByText('進行中')).toBeVisible();
    expect(within(view).getByRole('button', { name: '暫停' })).toBeEnabled();
    unmount();
  });

  it('says plainly why a task was not handed over', async () => {
    const { unmount } = renderCard(
      delegateCall(null, {
        state: 'error',
        output: '{"error":"Lucky is not an account this one may hand tasks to"}',
      }),
    );
    const view = await card(/修正登入頁的表單驗證/);
    expect(within(view).getByText('沒有派出')).toBeVisible();
    expect(
      within(view).getByText('Lucky is not an account this one may hand tasks to'),
    ).toBeVisible();
    expect(within(view).queryByRole('button', { name: '取消任務' })).toBeNull();
    unmount();
  });
});
