// The chat of a tab whose conversation is over: what was said stays, and nothing is asked or sent.
import { act, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from './ChatView';
import type { ChatItem, NoticeCode } from './chatModel';
import { useChatStore } from './chatStore';
import { patchChat, setRunning, showChat } from './chatTestKit';
import { readDraft, setDraftText } from './draft/draftStore';
import { StoppedBar } from './stopped/StoppedBar';
import { answerRequest, stopTurn } from './viewer/daemonChat';
import { createDaemonChat } from './viewer/daemonState';
import { feedViewer, putDaemonChat } from './viewer/daemonStore';
import { chatRef, DaemonLog } from './viewer/fixtures/daemonLog';
import { userBody } from './viewer/fixtures/messages';
import { endViewer } from './viewer/viewerOver';
import { INITIAL_VIEW } from './viewer/viewState';

vi.mock('./viewer/daemonChat', async (original) => ({
  ...(await original<typeof import('./viewer/daemonChat')>()),
  answerRequest: vi.fn(),
  stopTurn: vi.fn(),
}));

const TAB = 'tab';
const EARLIER = { name: '顯示更早的內容' };
const RUNNING = /思考中|等待你的回應/;
const AFTER_START = '啟動帳號後能看更早的';
const AFTER_CONTINUE = '繼續後能看更早的';

const tabOf = (view: InstanceView): TerminalTab => ({
  id: TAB,
  slot: view.instance.slot,
  kind: 'claude',
  cwd: '/work',
  chat: true,
  title: 'app',
  phase: 'exited',
  exitCode: 0,
  endedByStop: true,
  error: null,
});
const said = (text: string): ChatItem => ({ kind: 'user', id: 'user-1', text, images: [] });
const asks = {
  kind: 'request',
  id: 'request-1',
  request: 'permission',
  tool: 'Bash',
  input: { command: 'npm test' },
  canRemember: false,
  state: 'pending',
  summary: '',
  suggestions: [],
} as ChatItem;

function Shown({ isOver }: { isOver: boolean }) {
  const tab = useTerminalStore((state) => state.tabs[TAB]);
  if (!tab) return null;
  const bar = <StoppedBar tab={tab} onReopen={() => {}} onClose={() => {}} />;
  return <ChatView tabId={TAB} folder="app" stopped={isOver ? bar : null} />;
}

async function view(isOver = true, view = sampleInstance('work')) {
  useTerminalStore.setState({ tabs: { [TAB]: tabOf(view) } });
  const rendered = renderWithProviders(<Shown isOver={isOver} />);
  const chat = within(await screen.findByRole('region', { name: 'Claude 對話' }));
  return { ...rendered, chat };
}

function pressEscape() {
  act(() => {
    const key = { key: 'Escape', bubbles: true, cancelable: true };
    document.body.dispatchEvent(new KeyboardEvent('keydown', key));
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  useChatStore.setState({ chats: {}, viewers: {} });
});
afterEach(() => {
  setDraftText(TAB, '');
  useTerminalStore.setState({ tabs: {} });
  useChatStore.setState({ chats: {}, viewers: {} });
});

describe('a conversation that is over', () => {
  it('stays to be read, with the bar where the message box was', async () => {
    showChat(TAB, { items: [said('fix the login')], phase: 'unavailable' });
    const { chat } = await view();
    expect(chat.getByText('fix the login')).toBeInTheDocument();
    expect(chat.getByRole('region', { name: '已停止' })).toBeInTheDocument();
    expect(chat.queryByRole('textbox')).toBeNull();
  });

  it('asks nothing, shows nothing running, and sends nothing on Esc', async () => {
    showChat(TAB, { items: [said('fix the login'), asks] });
    // As another window has it: the conversation goes on there, and is only read here.
    setRunning(TAB, true);
    const { chat, unmount } = await view();
    expect(chat.queryByRole('region', { name: /允許 Bash/ })).toBeNull();
    expect(chat.queryAllByText(RUNNING)).toEqual([]);
    pressEscape();
    expect(answerRequest).not.toHaveBeenCalled();
    expect(stopTurn).not.toHaveBeenCalled();
    unmount();

    // The same conversation while the tab still has it asks, and Esc answers.
    const live = await view(false);
    expect(live.chat.getByRole('region', { name: /允許 Bash/ })).toBeInTheDocument();
    expect(live.chat.queryAllByText(RUNNING)).not.toEqual([]);
    pressEscape();
    expect(answerRequest).toHaveBeenCalledTimes(1);
  });

  it('offers no way to send anything from what went wrong: it would go to the other window', async () => {
    const failed = (id: string, code: NoticeCode, detail: string): ChatItem => ({
      kind: 'notice',
      id,
      code,
      detail,
    });
    const goOn = { name: '繼續' };
    const close = { name: '關閉終端機裡的選單' };
    showChat(TAB, {
      items: [said('fix the login'), failed('e1', 'turn_error', 'API Error: 529 Overloaded.')],
    });
    const over = await view();
    expect(within(over.chat.getByRole('log')).queryByRole('button', goOn)).toBeNull();
    over.unmount();
    const live = await view(false);
    expect(within(live.chat.getByRole('log')).getByRole('button', goOn)).toBeInTheDocument();
    live.unmount();

    const blocked = [said('fix the login'), failed('e2', 'submit_blocked', 'dialog')];
    showChat(TAB, { items: blocked, terminalMenu: true });
    const second = await view();
    expect(within(second.chat.getByRole('log')).queryByRole('button', close)).toBeNull();
    second.unmount();
    const held = await view(false);
    expect(within(held.chat.getByRole('log')).getByRole('button', close)).toBeInTheDocument();
  });

  it('keeps what was being written, and has it in the box again once it goes on', async () => {
    showChat(TAB, { items: [said('fix the login')] });
    setDraftText(TAB, 'and the tests');
    const over = await view();
    expect(over.chat.queryByDisplayValue('and the tests')).toBeNull();
    expect(readDraft(TAB).text).toBe('and the tests');
    over.unmount();
    act(() => patchChat(TAB, { phase: 'active' }));
    const { chat } = await view(false);
    expect(chat.getByRole('textbox')).toHaveValue('and the tests');
  });
});

describe('what came before the messages held', () => {
  /** Only the end of the conversation is held; the rest is a page away. */
  function open(isOver: boolean) {
    const log = new DaemonLog();
    log.add('user-1', userBody('the latest words'));
    putDaemonChat(
      TAB,
      createDaemonChat(chatRef(), { ...INITIAL_VIEW, phase: 'active', pane: 'chat' }),
    );
    feedViewer(TAB, { kind: 'opened', opened: log.opened(200, 'hn') });
    if (!isOver) return;
    useChatStore.setState((state) => {
      const chat = state.viewers[TAB];
      if (!chat) return state;
      const viewer = endViewer(chat.viewer, Date.now());
      return { viewers: { ...state.viewers, [TAB]: { ...chat, viewer } } };
    });
  }

  it('is a page away while the conversation is open', async () => {
    open(false);
    const { chat } = await view(false);
    expect(chat.getByRole('button', EARLIER)).toBeInTheDocument();
    expect(chat.queryByText(AFTER_START)).toBeNull();
  });

  it.each([
    ['the account has stopped', 'research', AFTER_START],
    ['only the conversation ended', 'work', AFTER_CONTINUE],
  ] as const)('is said to come once it goes on, when %s', async (_name, account, words) => {
    open(true);
    const { chat } = await view(true, sampleInstance(account));
    expect(await chat.findByText(words)).toBeInTheDocument();
    expect(chat.queryByRole('button', EARLIER)).toBeNull();
    expect(chat.getByText('the latest words')).toBeInTheDocument();
  });
});
