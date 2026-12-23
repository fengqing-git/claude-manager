import { act, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { holdChatHost, releaseChatHost } from '@/features/terminal/chatHosts';
import { fakeClient, liveHost } from '@/features/terminal/heldTestKit';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatItem, ErrorCode } from '@/gen/proto';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from './ChatView';
import { useChatStore } from './chatStore';
import { createDaemonChat } from './viewer/daemonState';
import { changeDaemonChat, feedViewer, putDaemonChat } from './viewer/daemonStore';
import { showEarlier } from './viewer/daemonWatch';
import { chatRef, DaemonLog, iso, SESSION, START_MS } from './viewer/fixtures/daemonLog';
import { userBody } from './viewer/fixtures/messages';
import { INITIAL_VIEW } from './viewer/viewState';

const TAB = 'tab';
const START = { name: '今天要做什麼？' };
const READING = '正在讀先前的內容';
const UNREAD = { name: '先前的對話暫時讀不出來' };
const PAST = { id: 'u-a', order: 9_000_000, at: iso(START_MS), body: userBody('long ago') };

const tab: TerminalTab = {
  id: TAB,
  slot: 5,
  kind: 'claude',
  cwd: '/Users/me/Developer/app',
  chat: true,
  title: 'app',
  phase: 'ready',
  exitCode: null,
  endedByStop: false,
  error: null,
};

async function view() {
  const { user } = renderWithProviders(<ChatView tabId={TAB} folder="app" />);
  return { user, chat: within(await screen.findByRole('region', { name: 'Claude 對話' })) };
}

/** The tab's watch opens on `log`; the rest of the conversation is a page away with `earlier`. */
function open(earlier?: string, log = new DaemonLog()) {
  act(() => {
    feedViewer(TAB, { kind: 'opened', opened: log.opened(200, earlier) });
  });
}

function fail(code: ErrorCode) {
  act(() => {
    feedViewer(TAB, { kind: 'earlierFailed', cursor: 'hn', code });
  });
}

function bring(items: ChatItem[]) {
  act(() => {
    feedViewer(TAB, { kind: 'earlier', cursor: 'hn', page: { items } });
  });
}

const askAgain = () => act(() => showEarlier(TAB));
const shown = () => useChatStore.getState().chats[TAB];

beforeEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
  putDaemonChat(
    TAB,
    createDaemonChat(chatRef(), { ...INITIAL_VIEW, phase: 'active', pane: 'chat' }),
  );
});
afterEach(() => {
  useTerminalStore.setState({ tabs: {} });
  useChatStore.setState({ chats: {}, viewers: {} });
});

describe('a conversation with a past', () => {
  it('says it is being read before the daemon’s first word of it', async () => {
    useTerminalStore.setState({ tabs: { [TAB]: { ...tab, resume: SESSION } } });
    const { chat } = await view();
    expect(chat.getByText(READING)).toBeInTheDocument();
    expect(chat.queryByRole('heading', START)).toBeNull();
  });

  it('is still being read after one failure, and says so after the next', async () => {
    const { chat } = await view();
    open('hn');
    expect(chat.getByRole('status')).toHaveTextContent(READING);
    fail('not_found');
    expect(chat.getByRole('status')).toHaveTextContent(READING);
    expect(chat.queryByRole('heading', UNREAD)).toBeNull();
    askAgain();
    fail('not_found');
    expect(chat.getByRole('heading', UNREAD)).toBeInTheDocument();
    expect(chat.queryByRole('heading', START)).toBeNull();
  });

  it.each<[ErrorCode]>([['instance_not_running'], ['guest_unreachable']])(
    'waits for the account’s sandbox after %s',
    async (code) => {
      const { chat } = await view();
      open('hn');
      fail(code);
      expect(chat.getByRole('heading', { name: '正在等這個帳號的沙箱' })).toBeInTheDocument();
      expect(chat.queryByRole('heading', START)).toBeNull();
      askAgain();
      bring([PAST]);
      expect(chat.getByText('long ago')).toBeInTheDocument();
    },
  );

  it('is never taken for a new one when nothing of it could be found', async () => {
    const { chat } = await view();
    open('hn');
    bring([]);
    expect(chat.getByRole('heading', { name: '沒有讀到先前的對話' })).toBeInTheDocument();
    expect(chat.getByRole('button', { name: '再試' })).toBeInTheDocument();
    expect(chat.queryByRole('heading', START)).toBeNull();
  });

  it('keeps saying what is wrong while it is asked for again, then gives way to it', async () => {
    const { chat, user } = await view();
    open('hn');
    fail('internal');
    askAgain();
    fail('internal');
    expect(shown()?.isLoadingHistory).toBe(false);
    await user.click(chat.getByRole('button', { name: '再試' }));
    expect(shown()?.isLoadingHistory).toBe(true);
    expect(chat.getByRole('button', { name: '再試' })).toHaveAttribute('data-pending');
    expect(chat.getByRole('heading', UNREAD)).toBeInTheDocument();
    bring([PAST]);
    expect(chat.getByText('long ago')).toBeInTheDocument();
    expect(chat.queryByRole('heading', UNREAD)).toBeNull();
  });

  it('can be read in the terminal meanwhile', async () => {
    const { chat, user } = await view();
    open('hn');
    fail('instance_not_running');
    await user.click(chat.getByRole('button', { name: '到終端機看' }));
    expect(shown()?.pane).toBe('terminal');
  });

  it.each([
    ['it was taken up again', 'host_ended', 'daemon_restarted'],
    ['its full access is off', 'full_access_ended', 'default'],
  ] as const)('is waited for though the mark that %s is there', async (_mark, code, detail) => {
    const { chat } = await view();
    act(() => useChatStore.getState().notify(TAB, code, detail, START_MS));
    open('hn');
    expect(chat.getByRole('status')).toHaveTextContent(READING);
  });

  it('says above the messages held what keeps older ones away, and asks for them again', async () => {
    const { chat, user } = await view();
    const log = new DaemonLog();
    log.add('user-1', userBody('hello'));
    open('hn', log);
    expect(chat.queryByRole('status')).toBeNull();
    await user.click(chat.getByRole('button', { name: '顯示更早的內容' }));
    fail('internal');
    const note = '讀不到這段對話先前的內容，但 Claude 仍記得。';
    expect(chat.getByRole('status')).toHaveTextContent(note);
    await user.click(chat.getByRole('button', { name: '再試' }));
    expect(shown()?.isLoadingHistory).toBe(true);
    expect(chat.getByRole('status')).toHaveTextContent(note);
    bring([PAST]);
    expect(chat.getByText('long ago')).toBeInTheDocument();
    expect(chat.queryByRole('status')).toBeNull();
  });
});

describe('a conversation longer than the view holds', () => {
  it('says there is more, and does not pass for one shown from its beginning', async () => {
    const plugin = { id: 'p1', slug: 'tidy', name: 'Tidy' };
    const host = liveHost({ id: TAB }, { engine: 'daemon', record: { madeFor: 'plugin', plugin } });
    holdChatHost(TAB, host, fakeClient().client);
    const { chat } = await view();
    const log = new DaemonLog();
    log.add('user-1', userBody('hello'));
    open(undefined, log);
    const more = '更早的內容太多，這裡不再顯示，可以到終端機看。';
    // Whose the conversation is stands above its first message.
    const opener = { name: '插件「Tidy」開的對話' };
    expect(chat.getByRole('complementary', opener)).toBeInTheDocument();
    expect(chat.queryByText(more)).toBeNull();
    act(() =>
      changeDaemonChat(TAB, (state) => ({ ...state, viewer: { ...state.viewer, isCut: true } })),
    );
    expect(chat.getByText(more)).toBeInTheDocument();
    expect(chat.queryByRole('complementary', opener)).toBeNull();
    expect(chat.queryByRole('button', { name: '顯示更早的內容' })).toBeNull();
    releaseChatHost(TAB);
  });
});

describe('a new conversation', () => {
  it('opens on its first page', async () => {
    const { chat } = await view();
    expect(chat.getByRole('heading', START)).toBeInTheDocument();
    open();
    expect(chat.getByRole('heading', START)).toBeInTheDocument();
  });
});
