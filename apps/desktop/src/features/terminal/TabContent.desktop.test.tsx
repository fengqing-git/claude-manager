// A chat tab whose conversation went on in the account's Claude Desktop.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ChatPaneSwitch } from '@/features/claudeChat/ChatPaneSwitch';
import { restartTab } from '@/features/claudeChat/chatStart';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { hostEndedOf, takeHostEnded } from '@/features/claudeChat/hosting/hostEnded';
import { dropMove, moveKey, showMove } from '@/features/continueInDesktop/moves';
import type { DaemonClient } from '@/ipc/client';
import { apiError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import type { ApiError } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { applyChatHostEvent, holdChatHost, resetChatHosts } from './chatHosts';
import { duplicateConversation } from './conversationActions';
import { liveHost } from './heldTestKit';
import { TabContent } from './TabContent';
import { closeTabByPerson as closeTab } from './tabActions';
import { type TerminalTab, useTerminalStore } from './terminalStore';

vi.mock('./TerminalView', () => ({ TerminalView: () => <div data-testid="terminal" /> }));
vi.mock('./tabActions', async (original) => ({
  ...(await original<typeof import('./tabActions')>()),
  closeTabByPerson: vi.fn(),
}));
vi.mock('./conversationActions', async (original) => ({
  ...(await original<typeof import('./conversationActions')>()),
  duplicateConversation: vi.fn(() => null),
}));
vi.mock('@/features/claudeChat/chatStart', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/chatStart')>()),
  restartTab: vi.fn(async () => {}),
}));

const SESSION = '0192f7a0-0006-7000-8001-000000000005';
const work = sampleInstance('work');

function Shown({ id }: { id: string }) {
  const tab = useTerminalStore((state) => state.tabs[id]);
  return tab ? <TabContent tab={tab} view={work} /> : null;
}

/** With the account as it is now, for a tab that waits for its sign-in. */
function LiveShown({ id }: { id: string }) {
  const tab = useTerminalStore((state) => state.tabs[id]);
  const view = useInstanceById(ids.work);
  return tab && view ? <TabContent tab={tab} view={view} /> : null;
}

/** The account's Claude Desktop has the conversation open. */
async function openThere({ client, desktopApp }: MockConnection) {
  await desktopApp.open(ids.work);
  await client.call('conversations.continueInDesktop', {
    instance: ids.work,
    session: SESSION,
    stop: false,
  });
}

/** Nobody can say where a conversation is open, or `answer` never comes. */
function sayNoPlaces(
  { client }: MockConnection,
  answer: () => Promise<unknown> = () => Promise.reject(apiError('guest_unreachable', 'no answer')),
) {
  // A spy that is there already would call itself for ever.
  const call: unknown = client.call;
  if (vi.isMockFunction(call)) call.mockRestore();
  const real = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method, params) =>
    method === 'conversations.inUse' ? answer() : real(method, params)) as DaemonClient['call']);
}

interface DesktopNow {
  isOpen: boolean;
  isElsewhere?: boolean;
}

function endedTab(held?: TerminalTab['held']): string {
  const store = useTerminalStore.getState();
  const id = store.openTab(work.instance.slot, 'claude', '/Users/me/Developer/app', {
    chat: true,
    resume: SESSION,
  });
  store.updateTab(id, { phase: 'exited', exitCode: 0, ...(held ? { held } : {}) });
  return id;
}

/**
 * The tab, with the conversation open in the account's Claude Desktop or that one closed;
 * `isElsewhere`: another Claude Manager shows it.
 */
async function wentToDesktop({ isOpen, isElsewhere = false }: DesktopNow) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const { client, desktopApp } = connection;
  if (isOpen) await openThere(connection);
  if (isElsewhere) vi.spyOn(desktopApp, 'statuses').mockResolvedValue([]);
  const call = vi.spyOn(client, 'call');
  const id = endedTab({ kind: 'ended', reason: 'claude_desktop' });
  const rendered = renderWithProviders(<Shown id={id} />, { connection });
  const calls = (method: string) => call.mock.calls.filter(([name]) => name === method);
  return { id, calls, ...rendered };
}

afterEach(() => {
  dropMove(moveKey(ids.work, SESSION));
  for (const id of Object.keys(useTerminalStore.getState().tabs)) takeHostEnded(id);
  useTerminalStore.getState().closeAll();
  useChatStore.setState({ chats: {} });
  resetChatHosts();
  toastQueue.clear();
  vi.mocked(restartTab).mockClear();
  vi.mocked(duplicateConversation).mockClear();
  vi.mocked(closeTab).mockClear();
});

describe('a tab whose conversation is in Claude Desktop', () => {
  it('says so in place of its last screen, and leads back there first', async () => {
    const { user, calls, unmount } = await wentToDesktop({ isOpen: true });
    const heading = await screen.findByRole('heading', { name: '這段對話正在桌面版繼續' });
    // The message box had the keyboard: the next Tab reaches these buttons.
    expect(heading.closest('[tabindex="-1"]')).toHaveFocus();
    expect(screen.queryByTestId('terminal')).toBeNull();
    const buttons = screen.getAllByRole('button');
    expect(buttons.map((button) => button.textContent)).toEqual([
      '回到桌面版',
      '在這裡繼續',
      '關閉',
    ]);
    expect(buttons[0]).toHaveAttribute('data-variant', 'primary');
    // Handed the conversation once more, Claude Desktop brings it to the front.
    await user.click(buttons[0] as HTMLElement);
    await waitFor(() => expect(calls('conversations.continueInDesktop')).toHaveLength(1));
    expect(restartTab).not.toHaveBeenCalled();
    unmount();
  });

  it('says what is sent as it goes on here, and what takes one press more', async () => {
    const { id, unmount } = await wentToDesktop({ isOpen: false });
    await screen.findByRole('button', { name: '在這裡繼續' });
    const message = (entry: string, state: 'waiting' | 'failed') => ({
      id: entry,
      text: entry,
      images: [],
      state,
    });
    act(() => showChat(id, { waiting: [message('one', 'waiting'), message('two', 'waiting')] }));
    expect(screen.getByText('排隊的 2 則訊息還在這裡，在這裡繼續時會送出。')).toBeInTheDocument();
    const kept = (button: string) =>
      `先留著的 2 則訊息還在這裡，在這裡繼續後按「${button}」才會送出。`;
    act(() => patchChat(id, { waiting: [message('one', 'failed'), message('two', 'waiting')] }));
    expect(screen.getByText(kept('再送一次'))).toBeInTheDocument();
    act(() => patchChat(id, { usageLimit: { window: 'five_hour', resetsAt: null } }));
    expect(screen.getByText(kept('立即送出'))).toBeInTheDocument();
    expect(screen.queryByText(/繼續時會送出/)).toBeNull();
    unmount();
  });

  it('asks before it goes on here while it is open there', async () => {
    const { id, user, calls, unmount } = await wentToDesktop({ isOpen: true });
    await screen.findByRole('heading', { name: '這段對話正在桌面版繼續' });
    const here = screen.getByRole('button', { name: '在這裡繼續' });

    await user.click(here);
    let dialog = await screen.findByRole('alertdialog', { name: /Work 的桌面版.*使用中/ });
    expect(calls('conversations.inUse')).toHaveLength(1);
    expect(restartTab).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: '分岔成新的對話' }));
    expect(duplicateConversation).toHaveBeenCalledExactlyOnceWith(id, SESSION, undefined);
    expect(restartTab).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());

    await user.click(here);
    dialog = await screen.findByRole('alertdialog', { name: /Work 的桌面版.*使用中/ });
    await user.click(within(dialog).getByRole('button', { name: '在這裡也繼續' }));
    await waitFor(() =>
      expect(restartTab).toHaveBeenCalledExactlyOnceWith(
        expect.objectContaining({ id, resume: SESSION }),
        expect.objectContaining({ instance: ids.work }),
        { kind: 'claude', cwd: '/Users/me/Developer/app' },
        true,
      ),
    );
    unmount();
  });

  it('asks also when another Claude Manager shows that Claude Desktop', async () => {
    const { user, unmount } = await wentToDesktop({ isOpen: true, isElsewhere: true });
    await screen.findByRole('heading', { name: '這段對話去了桌面版' });
    await user.click(screen.getByRole('button', { name: '在這裡繼續' }));
    expect(
      await screen.findByRole('alertdialog', { name: /Work 的桌面版.*使用中/ }),
    ).toBeInTheDocument();
    expect(restartTab).not.toHaveBeenCalled();
    unmount();
  });

  it('asks also while nobody can say whether it is still open there', async () => {
    const { connection, user, unmount } = await wentToDesktop({ isOpen: false });
    sayNoPlaces(connection);
    await user.click(await screen.findByRole('button', { name: '在這裡繼續' }));
    expect(
      await screen.findByRole('alertdialog', { name: '還不能確定這段對話有沒有開在別處' }),
    ).toBeInTheDocument();
    expect(restartTab).not.toHaveBeenCalled();
    unmount();
  });

  it('goes on here without a question when Claude Desktop is closed', async () => {
    const { id, user, unmount } = await wentToDesktop({ isOpen: false });
    expect(await screen.findByRole('heading', { name: '這段對話去了桌面版' })).toBeInTheDocument();
    const [here, there] = screen.getAllByRole('button');
    expect(here).toHaveTextContent('在這裡繼續');
    expect(here).toHaveAttribute('data-variant', 'primary');
    expect(there).toHaveTextContent('在桌面版開啟');
    await user.click(here as HTMLElement);
    await waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    expect(screen.queryByRole('alertdialog')).toBeNull();
    // The conversation marks where it was, once it goes on here.
    expect(hostEndedOf(id)).toBe('claude_desktop');
    unmount();
  });

  it('hears it from the background service, also after it said only that it ended', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const id = endedTab();
    const host = liveHost({ id }, { state: { kind: 'ended', endedBy: 'exited' } });
    holdChatHost(id, host, connection.client);
    const { unmount } = renderWithProviders(<Shown id={id} />, { connection });
    expect(await screen.findByRole('button', { name: '重新開啟' })).toBeInTheDocument();
    act(() =>
      applyChatHostEvent({
        event: 'chatHost.changed',
        data: { ...host, revision: 2, state: { kind: 'ended', endedBy: 'claude_desktop' } },
      }),
    );
    expect(screen.getByRole('heading', { name: '這段對話去了桌面版' })).toBeInTheDocument();
    unmount();
  });

  it('keeps count of the messages that wait here', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const id = endedTab({ kind: 'ended', reason: 'claude_desktop' });
    showChat(id, {
      sessionId: SESSION,
      waiting: [{ id: 'next', text: 'and then', images: [], state: 'waiting' }],
    });
    const { unmount } = renderWithProviders(<Shown id={id} />, { connection });
    expect(
      await screen.findByText('排隊的 1 則訊息還在這裡，在這裡繼續時會送出。'),
    ).toBeInTheDocument();
    unmount();
  });

  it('closes from its own button', async () => {
    const { id, user, unmount } = await wentToDesktop({ isOpen: false });
    await user.click(await screen.findByRole('button', { name: '關閉' }));
    expect(closeTab).toHaveBeenCalledExactlyOnceWith(id);
    unmount();
  });
});

describe('a tab whose conversation is on its way to Claude Desktop', () => {
  it('says so from the moment its session ended, with nothing to press', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const id = endedTab();
    showMove(
      { instance: ids.work, slot: work.instance.slot, session: SESSION, title: 'app' },
      { kind: 'handing' },
    );
    const { unmount } = renderWithProviders(<Shown id={id} />, { connection });
    expect(await screen.findByText('正在交給桌面版…')).toBeInTheDocument();
    expect(screen.queryByTestId('terminal')).toBeNull();
    expect(screen.queryByRole('button')).toBeNull();
    unmount();
  });

  it('says nothing of a terminal that would go on once its conversation ended', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const id = endedTab();
    showChat(id, { sessionId: SESSION });
    showMove(
      { instance: ids.work, slot: work.instance.slot, session: SESSION, title: 'app' },
      { kind: 'handing' },
    );
    const { unmount } = renderWithProviders(<Shown id={id} />, { connection });
    act(() => patchChat(id, { phase: 'unavailable', reason: 'bridge_ended', pane: 'terminal' }));
    expect(await screen.findByText('正在交給桌面版…')).toBeInTheDocument();
    expect(toastQueue.visibleToasts).toEqual([]);
    unmount();
  });

  it('has nothing of the conversation to switch to, though it was loaded', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const id = endedTab();
    showChat(id, {
      sessionId: SESSION,
      items: [{ kind: 'user', id: 'user-1', text: 'fix the login', images: [] }],
    });
    const subject = {
      instance: ids.work,
      slot: work.instance.slot,
      session: SESSION,
      title: 'app',
    };
    showMove(subject, { kind: 'handing' });
    const { unmount } = renderWithProviders(
      <>
        <ChatPaneSwitch tabId={id} />
        <Shown id={id} />
      </>,
      { connection },
    );
    act(() => patchChat(id, { phase: 'unavailable', reason: 'bridge_ended' }));
    expect(await screen.findByText('正在交給桌面版…')).toBeInTheDocument();
    expect(screen.queryByRole('radiogroup')).toBeNull();
    // Not taken after all, it is there to read again.
    act(() =>
      showMove(subject, { kind: 'failed', problem: { kind: 'answer', answer: 'notSignedIn' } }),
    );
    expect(screen.getByText('fix the login')).toBeInTheDocument();
    expect(screen.getByRole('radiogroup')).toBeInTheDocument();
    unmount();
  });

  it('shows its last screen again when Claude Desktop did not take it', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const id = endedTab();
    const subject = {
      instance: ids.work,
      slot: work.instance.slot,
      session: SESSION,
      title: 'app',
    };
    showMove(subject, { kind: 'handing' });
    const { unmount } = renderWithProviders(<Shown id={id} />, { connection });
    await screen.findByText('正在交給桌面版…');
    act(() =>
      showMove(subject, { kind: 'failed', problem: { kind: 'answer', answer: 'notSignedIn' } }),
    );
    expect(screen.getByTestId('terminal')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '重新開啟' })).toBeInTheDocument();
    unmount();
  });
});

describe('a tab that could not start a conversation Claude Desktop has', () => {
  function failedTab(error: ApiError): string {
    const id = endedTab();
    useTerminalStore.getState().updateTab(id, { phase: 'failed', exitCode: null, error });
    return id;
  }

  /** What the background service says as it starts one a Claude Desktop has open. */
  const openInDesktop = apiError('conversation_in_use', 'open', {
    place: 'openInDesktop',
    instance: ids.work,
  });

  it('asks at once when the background service found it there', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const id = endedTab();
    const { user, unmount } = renderWithProviders(<Shown id={id} />, { connection });
    await user.click(await screen.findByRole('button', { name: '重新開啟' }));
    await waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    expect(vi.mocked(restartTab).mock.lastCall?.[3]).toBe(false);
    act(() => useTerminalStore.getState().updateTab(id, { phase: 'failed', error: openInDesktop }));
    const dialog = await screen.findByRole('alertdialog', { name: /Work 的桌面版.*使用中/ });
    await user.click(within(dialog).getByRole('button', { name: '在這裡也繼續' }));
    await waitFor(() => expect(restartTab).toHaveBeenCalledTimes(2));
    expect(vi.mocked(restartTab).mock.lastCall?.[3]).toBe(true);
    unmount();
  });

  it('says that nobody could tell when the background service could not', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const id = endedTab();
    const { unmount } = renderWithProviders(<Shown id={id} />, { connection });
    await screen.findByRole('button', { name: '重新開啟' });
    const params = { ...openInDesktop.params, unsure: 'true' };
    act(() => {
      const error = { ...openInDesktop, params };
      useTerminalStore.getState().updateTab(id, { phase: 'failed', error });
    });
    const unsure = '還不能確定這段對話有沒有開在別處';
    expect(await screen.findByRole('alertdialog', { name: unsure })).toBeInTheDocument();
    expect(
      screen.getByText(`${unsure}。桌面版那邊沒有及時回應。按「重試」再查一次。`),
    ).toBeInTheDocument();
    unmount();
  });

  it('starts once, however often it is pressed before the background service answered', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    let answer = () => {};
    vi.mocked(restartTab).mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          answer = resolve;
        }),
    );
    const id = endedTab();
    const { user, unmount } = renderWithProviders(<Shown id={id} />, { connection });
    const again = await screen.findByRole('button', { name: '重新開啟' });
    await user.click(again);
    await waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    expect(again).toHaveAttribute('data-pending');
    await user.click(again);
    expect(restartTab).toHaveBeenCalledOnce();
    await act(async () => answer());
    expect(again).not.toHaveAttribute('data-pending');
    await user.click(again);
    await waitFor(() => expect(restartTab).toHaveBeenCalledTimes(2));
    unmount();
  });

  it('says so when it is looked at later, and asks once the person tries again', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    // Nobody can say so a second time: it may be there still.
    sayNoPlaces(connection);
    const id = failedTab(openInDesktop);
    const { user, unmount } = renderWithProviders(<Shown id={id} />, { connection });
    expect(await screen.findByText(/^桌面版還開著這段對話。/)).toBeInTheDocument();
    expect(screen.queryByRole('alertdialog')).toBeNull();
    await user.click((await screen.findAllByRole('button', { name: '重試' }))[0] as HTMLElement);
    expect(
      await screen.findByRole('alertdialog', { name: '還不能確定這段對話有沒有開在別處' }),
    ).toBeInTheDocument();
    expect(restartTab).not.toHaveBeenCalled();
    unmount();
  });

  it('asks before it tries again', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await openThere(connection);
    // Another Claude Manager may show that Claude Desktop: this window need not know of it.
    vi.spyOn(connection.desktopApp, 'statuses').mockResolvedValue([]);
    // Taken over a moment after it went there: that one is only on its way up.
    const id = failedTab(apiError('conversation_in_use', 'open', { place: 'desktop' }));
    const { user, unmount } = renderWithProviders(<Shown id={id} />, { connection });
    expect(
      await screen.findByText('桌面版正在接手這段對話。請等幾秒，再重試一次。'),
    ).toBeInTheDocument();
    await user.click((await screen.findAllByRole('button', { name: '重試' }))[0] as HTMLElement);
    const dialog = await screen.findByRole('alertdialog', { name: /Work 的桌面版.*使用中/ });
    expect(restartTab).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: '在這裡也繼續' }));
    await waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    unmount();
  });

  it.each(['failed', 'exited'] as const)(
    'asks also when it would start by itself, once the account is signed in (%s)',
    async (phase) => {
      const connection = createMockConnection({ live: false, latency: 0 });
      connection.scenarios.engines(1, 'nobody');
      await openThere(connection);
      vi.spyOn(connection.desktopApp, 'statuses').mockResolvedValue([]);
      const refused = apiError('engine_signed_out', 'no', { engine: 'cli' });
      const id = phase === 'failed' ? failedTab(refused) : endedTab();
      if (phase === 'exited') {
        // Its host is what was refused.
        const state = { kind: 'failed' as const, error: refused };
        const terminal = { state, first: 0, next: 0, size: null, hasViewer: false };
        holdChatHost(id, liveHost({ id }, { terminal }), connection.client);
      }
      const { unmount } = renderWithProviders(<LiveShown id={id} />, { connection });
      await screen.findByRole('heading', { name: '這個帳號還沒登入 Claude' });
      act(() => connection.scenarios.engines(1, 'cliOnly'));
      const asked = { name: /Work 的桌面版.*使用中/ };
      expect(await screen.findByRole('alertdialog', asked, { timeout: 3000 })).toBeInTheDocument();
      expect(restartTab).not.toHaveBeenCalled();
      unmount();
    },
  );

  it('does not start by itself either while nobody can say where it is open', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(1, 'nobody');
    sayNoPlaces(connection);
    const id = failedTab(apiError('engine_signed_out', 'no', { engine: 'cli' }));
    const { user, unmount } = renderWithProviders(<LiveShown id={id} />, { connection });
    await screen.findByRole('heading', { name: '這個帳號還沒登入 Claude' });
    act(() => connection.scenarios.engines(1, 'cliOnly'));
    const unsure = { name: '還不能確定這段對話有沒有開在別處' };
    const dialog = await screen.findByRole('alertdialog', unsure, { timeout: 3000 });
    expect(restartTab).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: '在這裡也繼續' }));
    await waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    unmount();
  });

  it('keeps its account when the person does not go on with the other one after all', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(1, 'desktopReady');
    await openThere(connection);
    vi.spyOn(connection.desktopApp, 'statuses').mockResolvedValue([]);
    const id = failedTab(apiError('engine_signed_out', 'no', { engine: 'cli' }));
    const { user, unmount } = renderWithProviders(<LiveShown id={id} />, { connection });
    const goOn = async (answer: string) => {
      await user.click(await screen.findByRole('button', { name: /^改用桌面版.*繼續$/ }));
      const dialog = await screen.findByRole('alertdialog', { name: /Work 的桌面版.*使用中/ });
      await user.click(within(dialog).getByRole('button', { name: answer }));
    };
    const engine = () => useTerminalStore.getState().tabs[id]?.engine;
    await goOn('取消');
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(engine()).toBeUndefined();
    // The copy is what goes on with the other one then.
    await goOn('分岔成新的對話');
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(duplicateConversation).toHaveBeenCalledExactlyOnceWith(id, SESSION, 'desktop');
    expect(engine()).toBeUndefined();
    expect(restartTab).not.toHaveBeenCalled();

    await goOn('在這裡也繼續');
    await waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    expect(vi.mocked(restartTab).mock.lastCall?.[0]).toMatchObject({ id, engine: 'desktop' });
    unmount();
  });

  it('keeps its account too when it goes off the screen before it started', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(1, 'desktopReady');
    sayNoPlaces(connection, () => new Promise(() => {}));
    const id = failedTab(apiError('engine_signed_out', 'no', { engine: 'cli' }));
    const { user, unmount } = renderWithProviders(<LiveShown id={id} />, { connection });
    await user.click(await screen.findByRole('button', { name: /^改用桌面版.*繼續$/ }));
    const engine = () => useTerminalStore.getState().tabs[id]?.engine;
    expect(engine()).toBe('desktop');
    unmount();
    expect(engine()).toBeUndefined();
    expect(restartTab).not.toHaveBeenCalled();
  });

  it('says that it is on its way there, with nothing to press', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const id = failedTab(apiError('busy', 'starting'));
    showMove(
      { instance: ids.work, slot: work.instance.slot, session: SESSION, title: 'app' },
      { kind: 'handing' },
    );
    const { unmount } = renderWithProviders(<Shown id={id} />, { connection });
    expect(await screen.findByText('正在交給桌面版…')).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
    unmount();
  });

  it('tries again without a question when nothing else has it', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const id = failedTab(apiError('busy', 'starting'));
    const { user, unmount } = renderWithProviders(<Shown id={id} />, { connection });
    await user.click((await screen.findAllByRole('button', { name: '重試' }))[0] as HTMLElement);
    await waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });
});

describe('a tab that ended by itself while Claude Desktop is open', () => {
  it('starts again without a question when nothing else has its conversation', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.desktopApp.open(ids.work);
    const call = vi.spyOn(connection.client, 'call');
    const id = endedTab();
    const { user, unmount } = renderWithProviders(<Shown id={id} />, { connection });
    await user.click(await screen.findByRole('button', { name: '重新開啟' }));
    await waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    expect(call.mock.calls.some(([method]) => method === 'conversations.inUse')).toBe(true);
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });
});
