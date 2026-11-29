import { act, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CloseWorktreeDialog } from './CloseWorktreeDialog';
import type { CloseAsk } from './worktreeClose';

/** The queue's head as the dialog sees it, set by each test. */
const queue = vi.hoisted(() => {
  const listeners = new Set<() => void>();
  const state: { ask: unknown; answers: [string, string][] } = { ask: null, answers: [] };
  return {
    state,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    set(ask: unknown) {
      state.ask = ask;
      for (const listener of [...listeners]) listener();
    },
  };
});

vi.mock('./worktreeClose', async (original) => {
  const { useSyncExternalStore } = await import('react');
  return {
    ...(await original<typeof import('./worktreeClose')>()),
    useCloseAsk: () => useSyncExternalStore(queue.subscribe, () => queue.state.ask),
    // As the real queue does: an answer takes the question away.
    answerClose: (tabId: string, answer: string) => {
      queue.state.answers.push([tabId, answer]);
      queue.set(null);
    },
  };
});

const ask = (change: Partial<CloseAsk> = {}): CloseAsk => ({
  tabId: 'tab-1',
  name: 'fix-login',
  branch: 'worktree-fix-login',
  changes: 3,
  ahead: 2,
  isChecking: false,
  ...change,
});
const raise = (next: CloseAsk | null) => act(() => queue.set(next));
const answers = () => queue.state.answers;

async function dialog(first: CloseAsk | null = ask(), language?: 'en') {
  queue.set(first);
  const rendered = renderWithProviders(<CloseWorktreeDialog slot={1} />, { language });
  const element = first ? await screen.findByRole('alertdialog') : null;
  return { ...rendered, dialog: element as HTMLElement };
}

beforeEach(() => {
  queue.state.answers = [];
  queue.set(null);
});

describe('closing a tab whose worktree holds work', () => {
  it('asks under the worktree’s name, says what it holds, and offers to keep it first', async () => {
    const { dialog: asked } = await dialog();
    expect(asked).toHaveAccessibleName('關閉「fix-login」');
    expect(
      within(asked).getByText('這個 worktree 還有 3 個沒有 commit 的變更、2 個新的 commit。'),
    ).toBeInTheDocument();
    expect(
      within(asked).getByText('保留的話，檔案與分支都留著，之後可以從 Worktree 清單接回。'),
    ).toBeInTheDocument();
    const buttons = within(asked)
      .getAllByRole('button')
      .map((button) => button.textContent);
    // Removing stands first and apart; the answer that keeps everything comes last.
    expect(buttons).toEqual(['移除…', '取消', '保留並關閉']);
    expect(within(asked).getByRole('button', { name: '移除…' })).toHaveClass('apart');
    await waitFor(() =>
      expect(within(asked).getByRole('button', { name: '保留並關閉' })).toHaveFocus(),
    );
    expect(answers()).toEqual([]);
  });

  it('names only what there is: changes, or commits', async () => {
    const { dialog: asked } = await dialog(ask({ ahead: 0 }));
    expect(
      within(asked).getByText('這個 worktree 還有 3 個沒有 commit 的變更。'),
    ).toBeInTheDocument();
    await raise(null);
    await raise(ask({ tabId: 'tab-2', changes: 0, ahead: 1 }));
    expect(await screen.findByText('這個 worktree 還有 1 個新的 commit。')).toBeInTheDocument();
  });

  it('says so when nobody could tell what the worktree holds', async () => {
    const { dialog: asked } = await dialog(ask({ changes: null, ahead: null }));
    expect(
      within(asked).getByText('無法確認這個 worktree 裡有沒有還沒保存的工作。'),
    ).toBeInTheDocument();
  });

  it('asks while git still counts, with every answer ready, and takes in what git finds', async () => {
    const checking = ask({ changes: null, ahead: null, isChecking: true });
    const { user, dialog: asked } = await dialog(checking);
    expect(
      within(asked).getByText('正在確認這個 worktree 裡有沒有還沒保存的工作…'),
    ).toBeInTheDocument();
    expect(within(asked).queryByText(/無法確認這個 worktree/)).toBeNull();
    const buttons = within(asked)
      .getAllByRole('button')
      .map((button) => button.textContent);
    expect(buttons).toEqual(['移除…', '取消', '保留並關閉']);
    // The person is in the second question when git answers: it stays there, counted.
    await user.click(within(asked).getByRole('button', { name: '移除…' }));
    await raise(ask());
    expect(asked).toHaveAccessibleName('要移除「fix-login」嗎？');
    expect(
      within(asked).getByText(
        '會刪除這個 worktree 的檔案、3 個沒有 commit 的變更、2 個新的 commit，以及分支 worktree-fix-login。無法復原。',
      ),
    ).toBeInTheDocument();
    await user.click(within(asked).getByRole('button', { name: '上一步' }));
    expect(
      within(asked).getByText('這個 worktree 還有 3 個沒有 commit 的變更、2 個新的 commit。'),
    ).toBeInTheDocument();
    expect(answers()).toEqual([]);
  });

  it('keeps the worktree while git still counts', async () => {
    const { user, dialog: asked } = await dialog(ask({ changes: null, isChecking: true }));
    await user.click(within(asked).getByRole('button', { name: '保留並關閉' }));
    expect(answers()).toEqual([['tab-1', 'keep']]);
  });

  it('keeps the worktree and closes', async () => {
    const { user, dialog: asked } = await dialog();
    await user.click(within(asked).getByRole('button', { name: '保留並關閉' }));
    expect(answers()).toEqual([['tab-1', 'keep']]);
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  });

  it('keeps it on Enter, the dialog’s first answer', async () => {
    const { user, dialog: asked } = await dialog();
    await waitFor(() =>
      expect(within(asked).getByRole('button', { name: '保留並關閉' })).toHaveFocus(),
    );
    await user.keyboard('{Enter}');
    expect(answers()).toEqual([['tab-1', 'keep']]);
  });

  it('leaves the tab open on Cancel and on Escape', async () => {
    const { user, dialog: asked } = await dialog();
    await user.click(within(asked).getByRole('button', { name: '取消' }));
    expect(answers()).toEqual([['tab-1', 'cancel']]);
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());

    await raise(ask());
    await screen.findByRole('alertdialog');
    await user.keyboard('{Escape}');
    expect(answers()).toEqual([
      ['tab-1', 'cancel'],
      ['tab-1', 'cancel'],
    ]);
  });

  it('does not close on a click beside it', async () => {
    const { user } = await dialog();
    await user.click(document.querySelector('[data-modal-overlay]') as HTMLElement);
    expect(answers()).toEqual([]);
    expect(screen.getByRole('alertdialog')).toBeInTheDocument();
  });
});

describe('removing the worktree with the tab', () => {
  it('asks once more in the same dialog, saying what goes, with the way back in focus', async () => {
    const { user, dialog: asked } = await dialog();
    await user.click(within(asked).getByRole('button', { name: '移除…' }));
    // Nothing is decided yet.
    expect(answers()).toEqual([]);
    expect(screen.getByRole('alertdialog')).toBe(asked);
    expect(asked).toHaveAccessibleName('要移除「fix-login」嗎？');
    expect(
      within(asked).getByText(
        '會刪除這個 worktree 的檔案、3 個沒有 commit 的變更、2 個新的 commit，以及分支 worktree-fix-login。無法復原。',
      ),
    ).toBeInTheDocument();
    expect(within(asked).queryByText(/保留的話/)).toBeNull();
    const buttons = within(asked)
      .getAllByRole('button')
      .map((button) => button.textContent);
    expect(buttons).toEqual(['上一步', '移除並關閉']);
    await waitFor(() =>
      expect(within(asked).getByRole('button', { name: '上一步' })).toHaveFocus(),
    );
  });

  it('removes and closes only from there', async () => {
    const { user, dialog: asked } = await dialog();
    await user.click(within(asked).getByRole('button', { name: '移除…' }));
    await user.click(within(asked).getByRole('button', { name: '移除並關閉' }));
    expect(answers()).toEqual([['tab-1', 'remove']]);
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  });

  it('goes back to the first question, with keeping in focus again', async () => {
    const { user, dialog: asked } = await dialog();
    await user.click(within(asked).getByRole('button', { name: '移除…' }));
    await user.click(within(asked).getByRole('button', { name: '上一步' }));
    expect(asked).toHaveAccessibleName('關閉「fix-login」');
    expect(answers()).toEqual([]);
    await waitFor(() =>
      expect(within(asked).getByRole('button', { name: '保留並關閉' })).toHaveFocus(),
    );
  });

  it('cancels the whole question on Escape', async () => {
    const { user, dialog: asked } = await dialog();
    await user.click(within(asked).getByRole('button', { name: '移除…' }));
    await user.keyboard('{Escape}');
    expect(answers()).toEqual([['tab-1', 'cancel']]);
  });

  it('does not promise to delete a branch that is not the worktree’s own', async () => {
    const { user, dialog: asked } = await dialog(ask({ branch: 'feature/login', ahead: 0 }));
    await user.click(within(asked).getByRole('button', { name: '移除…' }));
    expect(
      within(asked).getByText('會刪除這個 worktree 的檔案與 3 個沒有 commit 的變更。無法復原。'),
    ).toBeInTheDocument();
  });

  it('says what it cannot count as work that could not be checked', async () => {
    const { user, dialog: asked } = await dialog(ask({ changes: null, ahead: null }));
    await user.click(within(asked).getByRole('button', { name: '移除…' }));
    expect(
      within(asked).getByText(
        '會刪除這個 worktree 的檔案、無法確認的工作，以及分支 worktree-fix-login。無法復原。',
      ),
    ).toBeInTheDocument();
  });
});

describe('tabs that queue up to ask', () => {
  it('ask one after another in the same dialog, each from its first question', async () => {
    const { user, dialog: asked } = await dialog();
    await user.click(within(asked).getByRole('button', { name: '移除…' }));
    // The next tab's question is already the head of the queue when this one is answered.
    await raise(ask({ tabId: 'tab-2', name: 'bench-cache', branch: 'worktree-bench-cache' }));
    expect(asked).toHaveAccessibleName('關閉「bench-cache」');
    expect(within(asked).getByRole('button', { name: '保留並關閉' })).toBeInTheDocument();
    await user.click(within(asked).getByRole('button', { name: '保留並關閉' }));
    expect(answers()).toEqual([['tab-2', 'keep']]);
  });

  it('starts over for a tab asked about again after it was cancelled half way', async () => {
    const { user, dialog: asked } = await dialog();
    await user.click(within(asked).getByRole('button', { name: '移除…' }));
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());

    await raise(ask());
    const again = await screen.findByRole('alertdialog');
    expect(again).toHaveAccessibleName('關閉「fix-login」');
    expect(within(again).getByRole('button', { name: '保留並關閉' })).toBeInTheDocument();
  });

  it('shows nothing while no tab asks', async () => {
    await dialog(null);
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });
});

describe('in English', () => {
  it('counts one change and one commit as one', async () => {
    const { user, dialog: asked } = await dialog(ask({ changes: 1, ahead: 1 }), 'en');
    expect(asked).toHaveAccessibleName('Close “fix-login”');
    expect(
      within(asked).getByText('This worktree still has 1 uncommitted change and 1 new commit.'),
    ).toBeInTheDocument();
    await user.click(within(asked).getByRole('button', { name: 'Remove…' }));
    expect(asked).toHaveAccessibleName('Remove “fix-login”?');
    expect(within(asked).getByRole('button', { name: 'Remove and close' })).toBeInTheDocument();
  });
});
