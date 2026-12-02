// What a conversation in a worktree looks like: the rows the daemon's engine adds where the
// session starts in, goes into or leaves one, and a call the worktree's isolation refused.
import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatTranscript } from './ChatTranscript';
import type { ChatItem } from './chatModel';
import { useChatStore } from './chatStore';
import { showChat } from './chatTestKit';

const TAB = 'tab';
const REASON = '這段對話在 worktree 裡，不能改主要資料夾的檔案';

async function drawn(items: ChatItem[]) {
  showChat(TAB, { items });
  renderWithProviders(
    <ChatTranscript tabId={TAB} isRunning={false} isAwaiting={false} onShowTerminal={() => {}} />,
  );
  const log = await screen.findByRole('log');
  const rows = () => [...log.querySelectorAll('.row')].map((row) => row.textContent);
  return { log, rows };
}

const said = (id: string, text: string): ChatItem => ({ kind: 'user', id, text, images: [] });

afterEach(() => {
  useChatStore.setState({ chats: {} });
});

describe('a conversation that starts in a new worktree', () => {
  const start: ChatItem = {
    kind: 'worktree',
    id: 'worktree-start',
    change: 'created',
    name: 'fix-timeout',
    branch: 'worktree-fix-timeout',
    base: 'fresh',
    defaultBranch: 'main',
  };

  it('opens with the row that says where it runs', async () => {
    const { rows } = await drawn([start, said('user-1', '看一下主要資料夾')]);
    expect(rows()[0]).toBe('已建立 worktree fix-timeout · 分支 worktree-fix-timeout · 從 main');
  });

  it('explains the command the worktree kept out of the main folder, and calls nothing failed', async () => {
    const { log } = await drawn([
      start,
      said('user-1', '看一下主要資料夾'),
      {
        kind: 'tool',
        id: 'call-1',
        tool: 'Edit',
        input: { file_path: '/Users/me/Developer/app/README.md' },
        state: 'error',
        output: 'outside the worktree',
        blocked: 'worktree',
      },
      { kind: 'assistant', id: 'text-1', text: '主要資料夾的檔案我改不了。' },
    ]);
    expect(within(log).queryByText(/失敗/)).toBeNull();
    // The refused call's line says why, in words, where a failure would have been.
    const line = within(log).getByText(REASON).closest('button') as HTMLButtonElement;
    expect(line).toHaveAttribute('aria-expanded', 'false');
  });
});

describe('a conversation in which Claude goes into a worktree and comes back', () => {
  it('has a quiet row for each way, in place of the calls', async () => {
    const { log, rows } = await drawn([
      said('user-1', '進入 worktree 再開始'),
      {
        kind: 'worktree',
        id: 'worktree-1',
        change: 'entered',
        name: 'bright-running-fox',
        branch: 'worktree-bright-running-fox',
        base: null,
        defaultBranch: null,
      },
      said('user-2', '離開 worktree'),
      {
        kind: 'worktree',
        id: 'worktree-2',
        change: 'left',
        name: 'bright-running-fox',
        branch: null,
        base: null,
        defaultBranch: null,
      },
    ]);
    expect(rows()).toEqual([
      '進入 worktree bright-running-fox · 分支 worktree-bright-running-fox',
      '離開 worktree bright-running-fox',
    ]);
    expect(within(log).queryByText(/EnterWorktree|ExitWorktree/)).toBeNull();
  });
});
