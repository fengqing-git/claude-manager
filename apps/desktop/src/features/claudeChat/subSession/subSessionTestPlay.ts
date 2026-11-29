// Test support for sub-sessions: plays them on the mock through the app's own flows. A tab starts
// the way its terminal starts it (the bridge, then `claude` with the arguments it resolved), and
// the person's words go in through the message box. Each test file mocks the terminal registry
// with the `terminals` it hands here, since a mock is the file's own.
import { expect, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { TerminalSession } from '@/ipc/client';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { HOME, ids } from '@/ipc/mock/fixtures';
import { closeChatBridge, forgetChat, startChatBridge } from '../bridgeSession';
import type { ChatItem, ChatMode } from '../chatModel';
import { useChatStore } from '../chatStore';
import { sendMessage } from '../composerSend';
import { setAccountFolders } from './accountFolders';
import { forgetStartsAsked } from './startLimits';
import { useSubSessionStore } from './subSessionStore';

export const SLOT = 1;
export const CWD = `${HOME}/Developer/app`;

export interface PlayedTerminal {
  output: string;
  /** What its `claude` was started with. */
  args?: readonly string[];
  write(data: string): void;
  close(): void;
}

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

export const terminal = () => useTerminalStore.getState();

export function chat(tabId: string) {
  const found = useChatStore.getState().chats[tabId];
  if (!found) throw new Error(`no chat for ${tabId}`);
  return found;
}

export async function pass(milliseconds: number): Promise<void> {
  await vi.advanceTimersByTimeAsync(milliseconds);
  await vi.dynamicImportSettled();
}

export async function settle<T>(promise: Promise<T>): Promise<T> {
  let result: { value: T } | null = null;
  void promise.then((value) => {
    result = { value };
  });
  for (let waited = 0; result === null && waited < 120_000; waited += 50) await pass(50);
  if (result === null) throw new Error('never settled');
  return (result as { value: T }).value;
}

export const startCard = (tabId: string) =>
  chat(tabId).items.findLast(
    (item): item is RequestItem => item.kind === 'request' && item.request === 'session',
  );
export const childOf = (tabId: string) =>
  Object.values(terminal().tabs).find((tab) => tab.parent === tabId);
export const userTexts = (tabId: string) =>
  chat(tabId).items.flatMap((item) => (item.kind === 'user' ? [item.text] : []));
export const replies = (tabId: string) =>
  chat(tabId)
    .items.flatMap((item) => (item.kind === 'assistant' ? [item.text] : []))
    .join('\n');

/** A mock account and its played terminals, set up before each test and taken down after. */
export function playSubSessions(terminals: Map<string, PlayedTerminal>) {
  let connection: MockConnection;

  async function connect(tabId: string): Promise<void> {
    const tab = terminal().tabs[tabId];
    if (!tab) throw new Error(`no tab ${tabId}`);
    const args = await settle(
      startChatBridge(
        tabId,
        { client: connection.client, instance: ids.work },
        tab.cwd,
        tab.resume,
        tab.mode,
        tab.worktree,
        tab.fork,
        tab.newSession,
      ),
    );
    const decoder = new TextDecoder();
    const entry: PlayedTerminal = {
      output: '',
      args,
      write: (data) => session.write(data),
      close: () => session.close(),
    };
    terminals.set(tabId, entry);
    const session: TerminalSession = connection.client.attachTerminal(
      {
        instance: ids.work,
        program: { claude: { args } },
        cwd: tab.cwd,
        tty: { cols: 100, rows: 30, term: 'xterm-256color' },
        env: { colorterm: 'truecolor', termProgram: 'ClaudeManager', termProgramVersion: '0.0.0' },
        origin: 'Claude Manager',
        clipboard: true,
      },
      {
        onData: (data) => {
          entry.output += decoder.decode(data);
        },
        onEvent: (event) => {
          if ('ready' in event) terminal().updateTab(tabId, { phase: 'ready' });
          else if ('exit' in event) {
            terminal().updateTab(tabId, { phase: 'exited', exitCode: 0 });
            closeChatBridge(tabId);
          }
        },
      },
    );
    await pass(1500);
  }

  return {
    connect,

    async openParent(mode?: ChatMode): Promise<string> {
      const tabId = terminal().openTab(SLOT, 'claude', CWD, {
        chat: true,
        ...(mode ? { mode } : {}),
      });
      await connect(tabId);
      return tabId;
    },

    /** The person sends `text` from the message box. */
    async say(tabId: string, text: string): Promise<void> {
      expect(await settle(sendMessage(tabId, text, []))).toBe(true);
      await pass(600);
    },

    setUp(): void {
      vi.useFakeTimers();
      connection = createMockConnection({ live: false, latency: 0 });
      setAccountFolders(SLOT, [CWD]);
    },

    async tearDown(): Promise<void> {
      for (const tabId of Object.keys(terminal().tabs)) {
        forgetChat(tabId);
        terminals.get(tabId)?.close();
      }
      terminals.clear();
      terminal().closeAll();
      await pass(100);
      connection.dispose();
      setAccountFolders(SLOT, null);
      forgetStartsAsked();
      useSubSessionStore.setState({ links: {}, titles: {}, records: {} });
      vi.useRealTimers();
    },
  };
}
