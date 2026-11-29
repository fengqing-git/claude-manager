// What the mock's worktree situations look like in the conversation: the mock plays them through
// the app's own bridge session, and the rows are drawn from what that leaves in the chat. Each
// prompt is entered in the box of the tab's `claude`, as the composer sends it.
import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { forgetChat, startChatBridge } from './bridgeSession';
import { ChatTranscript } from './ChatTranscript';
import { useChatStore } from './chatStore';
import { sendMessage } from './composerSend';
import type { WorktreeLaunch } from './worktree/worktreeModel';

/** The tab's `claude`, which the terminal registry types into. */
const claudes = vi.hoisted(() => new Map<string, { write(text: string): void }>());

vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  inputTerminal: (tabId: string, data: string) => claudes.get(tabId)?.write(data),
  readTerminalTail: () => '',
}));

const FOLDER = '/Users/me/Developer/app';
const REASON = '這段對話在 worktree 裡，不能改主要資料夾的檔案';

let connection: MockConnection | null = null;
const opened: string[] = [];

/** Opens a chat tab on the mock as the app does, says each prompt, and lets its turn play out. */
async function talk(prompts: readonly string[], worktree?: WorktreeLaunch) {
  vi.useFakeTimers();
  const mock = createMockConnection({ live: false, latency: 0 });
  connection = mock;
  const tabId = useTerminalStore
    .getState()
    .openTab(1, 'claude', FOLDER, { chat: true, ...(worktree ? { worktree } : {}) });
  opened.push(tabId);
  const args = startChatBridge(
    tabId,
    { client: mock.client, instance: ids.work },
    FOLDER,
    undefined,
    undefined,
    worktree,
  );
  await vi.advanceTimersByTimeAsync(100);
  const claude = mock.client.attachTerminal(
    {
      instance: ids.work,
      program: { claude: { args: await args } },
      cwd: FOLDER,
      tty: { cols: 100, rows: 30, term: 'xterm-256color' },
      env: { colorterm: 'truecolor', termProgram: 'ClaudeManager', termProgramVersion: '0.0.0' },
      origin: 'Claude Manager',
      clipboard: true,
    },
    { onEvent: () => {}, onData: () => {} },
  );
  claudes.set(tabId, claude);
  await vi.advanceTimersByTimeAsync(1500);
  useTerminalStore.getState().updateTab(tabId, { phase: 'ready' });
  for (const prompt of prompts) {
    void sendMessage(tabId, prompt, []);
    await vi.advanceTimersByTimeAsync(2500);
  }
  vi.useRealTimers();
  const chat = useChatStore.getState().chats[tabId];
  if (!chat) throw new Error('the tab has no chat');
  expect(chat.isRunning).toBe(false);
  renderWithProviders(
    <ChatTranscript tabId={tabId} isRunning={false} isAwaiting={false} onShowTerminal={() => {}} />,
  );
  const log = await screen.findByRole('log');
  const rows = () => [...log.querySelectorAll('.row')].map((row) => row.textContent);
  return { log, rows };
}

afterEach(() => {
  vi.useRealTimers();
  claudes.clear();
  for (const tabId of opened.splice(0)) {
    forgetChat(tabId);
    useTerminalStore.getState().closeTab(tabId);
  }
  connection?.dispose();
  connection = null;
});

describe('a conversation the mock starts in a new worktree', () => {
  const launch: WorktreeLaunch = {
    name: 'fix-timeout',
    base: 'fresh',
    setsBase: false,
    isExisting: false,
  };

  it('opens with the row that says where it runs', async () => {
    const { rows } = await talk(['看一下主要資料夾'], launch);
    expect(rows()[0]).toBe('已建立 worktree fix-timeout · 分支 worktree-fix-timeout · 從 main');
  });

  it('explains the command the worktree kept out of the main folder, and calls nothing failed', async () => {
    const { log } = await talk(['看一下主要資料夾'], launch);
    expect(within(log).queryByText(/失敗/)).toBeNull();
    // The refused call's line says why, in words, where a failure would have been.
    const line = within(log).getByText(REASON).closest('button') as HTMLButtonElement;
    expect(line).toHaveAttribute('aria-expanded', 'false');
  });
});

describe('a conversation in which the mock’s Claude goes into a worktree and comes back', () => {
  it('has a quiet row for each way, in place of the calls', async () => {
    const { log, rows } = await talk(['進入 worktree 再開始', '離開 worktree']);
    expect(rows()).toEqual([
      '進入 worktree bright-running-fox · 分支 worktree-bright-running-fox',
      '離開 worktree bright-running-fox',
    ]);
    expect(within(log).queryByText(/EnterWorktree|ExitWorktree/)).toBeNull();
  });
});
