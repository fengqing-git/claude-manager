import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/ipc/mock/fixtures';
import { sampleJobs } from '@/ipc/mock/teamSamples';
import { useInstances } from '@/ipc/queries';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { takeHandover } from '../branch/handover';
import type { ToolItem } from '../chatModel';
import { useJobNavigation } from './jobNavigation';
import { TeamTaskCard } from './TeamTaskCard';

function call(job: string): ToolItem {
  return {
    kind: 'tool',
    id: `call-${job}`,
    tool: 'mcp__team__delegate',
    input: { account: 'Research', title: job, task: '' },
    state: 'done',
    output: `{"job":"${job}"}`,
  };
}

function renderCard(job: string) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const calls = vi.spyOn(connection.client, 'call');
  const editor = vi.spyOn(connection.host, 'openInEditor');
  return {
    ...renderWithProviders(<TeamTaskCard tabId="tab" tool={call(job)} />, { connection }),
    calls,
    editor,
  };
}

afterEach(() => {
  useTerminalStore.getState().closeAll();
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
});

describe('a task an agent on this computer did', () => {
  it('names the agent, offers no account to open, and copies a resume command', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const copy = vi.spyOn(connection.host, 'copyText');
    const tool = { ...call('ta2d4'), input: { account: 'Codex', title: '補齊部署腳本的錯誤訊息' } };
    const { user, unmount } = renderWithProviders(<TeamTaskCard tabId="tab" tool={tool} />, {
      connection,
    });
    const card = await screen.findByRole('article', { name: /派工給 Codex/ });
    // Its name, and the kind of agent where an account would show `claudeN`.
    await waitFor(() => expect(within(card).getAllByText('Codex')).toHaveLength(2));
    await user.click(within(card).getByRole('button', { name: '更多動作' }));
    const menu = await screen.findByRole('menu');
    expect(within(menu).queryByRole('menuitem', { name: /接手/ })).toBeNull();
    expect(within(menu).queryByRole('menuitem', { name: /開啟/ })).toBeNull();
    await user.click(within(menu).getByRole('menuitem', { name: /在終端機接續/ }));
    expect(copy).toHaveBeenCalledWith(
      "cd '/Users/me/Developer/app/.claude/worktrees/cm-codex-ta2d4' && codex resume 0199a7c2-5f1e-7c3a-9d2b-4e6f8a1b2c3d",
    );
    expect(await screen.findByText('已複製接續指令')).toBeInTheDocument();
    unmount();
  });
});

describe('after a task ends', () => {
  it('opens the full report beside the card, with files that open in the editor', async () => {
    const { user, editor, unmount } = renderCard('t3q9b');
    await user.click(await screen.findByRole('button', { name: '查看完整報告' }));
    const drawer = await screen.findByRole('dialog', { name: '完整報告' });
    expect(await within(drawer).findByText('做了什麼')).toBeInTheDocument();
    expect(within(drawer).getByText('worktree 裡還有 1 個檔案沒有 commit：')).toBeVisible();
    expect(within(drawer).getByText('Commit（2）')).toBeVisible();
    await user.click(
      within(drawer).getByRole('button', { name: '用編輯器開啟 src/login/validate.ts' }),
    );
    expect(editor).toHaveBeenCalledWith(
      ids.research,
      '/Users/me/Developer/app/.claude/worktrees/cm-research-t3q9b/src/login/validate.ts',
    );
    unmount();
  });

  it('cleans up only after saying what would be lost, then forces with a second yes', async () => {
    const { user, calls, unmount } = renderCard('t3q9b');
    await user.click(await screen.findByRole('button', { name: '更多動作' }));
    await user.click(await screen.findByRole('menuitem', { name: /清理/ }));
    const dialog = await screen.findByRole('alertdialog', { name: '清理「整理 API 文件」？' });
    expect(
      await within(dialog).findByText('worktree 裡還有 1 個檔案沒有 commit，清理後就找不回來了。'),
    ).toBeVisible();
    await user.click(within(dialog).getByRole('button', { name: '仍要清理' }));
    expect(calls).toHaveBeenCalledWith('team.clean', {
      job: 't3q9b',
      deleteBranch: false,
      force: true,
    });
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    unmount();
  });

  it('asks once more before deleting a branch the leader has not merged', async () => {
    const { user, calls, unmount } = renderCard('tf4l1');
    await user.click(await screen.findByRole('button', { name: '更多動作' }));
    await user.click(await screen.findByRole('menuitem', { name: /清理/ }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('checkbox', { name: /同時刪除分支/ }));
    await user.click(within(dialog).getByRole('button', { name: '清理' }));
    expect(await within(dialog).findByText(/還沒合併進主帳號目前的分支/)).toBeVisible();
    await user.click(within(dialog).getByRole('button', { name: '仍要刪除分支' }));
    expect(calls).toHaveBeenLastCalledWith('team.clean', {
      job: 'tf4l1',
      deleteBranch: true,
      force: true,
    });
    unmount();
  });

  it('offers no clean-up for a running or cleaned task', async () => {
    const running = renderCard('t7k2a');
    expect(await screen.findByRole('button', { name: '暫停' })).toBeVisible();
    expect(screen.queryByRole('button', { name: '更多動作' })).toBeNull();
    running.unmount();
    const cleaned = renderCard('tc8x2');
    await cleaned.user.click(await screen.findByRole('button', { name: '更多動作' }));
    const menu = await screen.findByRole('menu');
    expect(within(menu).queryByRole('menuitem', { name: /清理/ })).toBeNull();
    expect(within(menu).queryByRole('menuitem', { name: /接手/ })).toBeNull();
    cleaned.unmount();
  });

  it('replies from the card, and the helper carries on', async () => {
    const { user, calls, unmount } = renderCard('t3q9b');
    await user.click(await screen.findByRole('button', { name: '回覆 Research' }));
    const field = screen.getByRole('textbox', { name: '給 Research 的回覆' });
    expect(field).toHaveFocus();
    await user.type(field, '再補上錯誤碼的範例{Enter}');
    expect(calls).toHaveBeenCalledWith('team.reply', {
      job: 't3q9b',
      message: '再補上錯誤碼的範例',
    });
    expect(await screen.findByText('進行中')).toBeVisible();
    unmount();
  });
});

let navigation: ReturnType<typeof useJobNavigation> | null = null;

function Probe() {
  const nav = useJobNavigation();
  const { data } = useInstances();
  navigation = data ? nav : null;
  return null;
}

async function ready() {
  navigation = null;
  const rendered = renderWithProviders(<Probe />);
  await waitFor(() => expect(navigation).not.toBeNull());
  return rendered;
}

describe('going on from a task elsewhere', () => {
  const [, working, , done] = sampleJobs(Date.now());

  it('puts a review request in the leader’s box without sending it', async () => {
    const tab = useTerminalStore.getState().openTab(1, 'claude', '/Users/me/Developer/app', {
      chat: true,
    });
    useTerminalStore.getState().openTab(1, 'shell', '/Users/me/Developer/app');
    const { unmount } = await ready();
    if (!done) throw new Error('missing sample');
    navigation?.askToReview(done);
    const handover = takeHandover(tab);
    expect(handover?.text).toContain('cm/research/t3q9b');
    expect(handover?.text).toContain('請審查 Research');
    expect(useTerminalStore.getState().active[1]).toBe(tab);
    unmount();
  });

  it('opens a tab at the repository when the leader has no conversation open', async () => {
    const { unmount } = await ready();
    if (!working) throw new Error('missing sample');
    navigation?.askToReview(working);
    const [id] = useTerminalStore.getState().order[1] ?? [];
    expect(id && useTerminalStore.getState().tabs[id]?.cwd).toBe('/Users/me/Developer/app');
    expect(id && takeHandover(id)?.text).toContain('cm/personal/t7k2a');
    unmount();
  });

  it('takes a task over in the helper, in the same conversation', async () => {
    const { unmount } = await ready();
    if (!done) throw new Error('missing sample');
    navigation?.takeOver(done);
    const [id] = useTerminalStore.getState().order[4] ?? [];
    const tab = id ? useTerminalStore.getState().tabs[id] : undefined;
    expect(tab).toMatchObject({ cwd: done.worktree, chat: true, resume: done.session });
    unmount();
  });
});
