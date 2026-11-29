import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chatCalls } from '@/ipc/chat';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from './chatStore';
import { TerminalChatBar } from './TerminalChatBar';
import { dropLink, putLink } from './viewer/daemonLink';
import { createDaemonChat } from './viewer/daemonState';
import { feedViewer, putDaemonChat } from './viewer/daemonStore';
import { FakeChatClient } from './viewer/daemonTestKit';
import { useEngineFailures } from './viewer/engineFailure';
import { forgetEngine, noteEngine } from './viewer/engineSwitch';
import { chatRef, DaemonLog } from './viewer/fixtures/daemonLog';

const TAB = 'tab-bar';

/** The daemon the tab's actions go to: it takes every one. */
function link(): FakeChatClient {
  const fake = new FakeChatClient().answer('chat.command', () => ({ outcome: 'done' }));
  putLink({
    tabId: TAB,
    calls: chatCalls(fake as never),
    client: fake as never,
    instance: chatRef().instance,
    host: 'h1',
    capabilities: [],
    chat: chatRef(),
  });
  return fake;
}

function waitingOnCard(): void {
  const log = new DaemonLog();
  log.add('request-1', {
    kind: 'card',
    ask: { kind: 'permission', tool: 'Bash', subject: 'pnpm test', options: [] },
    state: { state: 'pending' },
  });
  putDaemonChat(TAB, createDaemonChat(chatRef()));
  feedViewer(TAB, { kind: 'opened', opened: log.opened() });
  useChatStore.getState().changeViewer(TAB, (state) => ({
    ...state,
    view: { ...state.view, phase: 'active', pane: 'terminal' },
  }));
}

beforeEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
  noteEngine(TAB, 'daemon');
});

afterEach(() => {
  dropLink(TAB);
  forgetEngine(TAB);
  useEngineFailures.setState({ tabs: {} });
});

describe('the bar over the terminal pane', () => {
  it('says Claude waits in the chat, and goes back there or hands the card to the terminal', async () => {
    const fake = link();
    waitingOnCard();
    const { user } = renderWithProviders(<TerminalChatBar tabId={TAB} onReopenOld={vi.fn()} />);
    const bar = await screen.findByRole('status');
    expect(bar).toHaveTextContent('Claude 在聊天裡等你回答');
    await user.click(screen.getByRole('button', { name: '在終端機回答' }));
    // The card is the terminal's now: nothing waits in the chat.
    expect(useChatStore.getState().chats[TAB]?.items[0]).toMatchObject({ state: 'moved' });
    expect(screen.queryByRole('status')).toBeNull();
    expect(fake.sent('chat.command')[0]).toMatchObject({
      action: { kind: 'answer', card: 'request-1', answer: { kind: 'terminal' } },
    });
  });

  it('takes the person back to the chat', async () => {
    waitingOnCard();
    const { user } = renderWithProviders(<TerminalChatBar tabId={TAB} onReopenOld={vi.fn()} />);
    await user.click(await screen.findByRole('button', { name: '回到聊天' }));
    expect(useChatStore.getState().chats[TAB]?.pane).toBe('chat');
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('stays away when nothing waits, and on a tab of the app’s own engine', () => {
    useChatStore.setState({ chats: {}, viewers: {} });
    renderWithProviders(<TerminalChatBar tabId={TAB} onReopenOld={vi.fn()} />);
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('offers the old way back once the engine failed', async () => {
    waitingOnCard();
    const onReopenOld = vi.fn();
    const { user } = renderWithProviders(<TerminalChatBar tabId={TAB} onReopenOld={onReopenOld} />);
    act(() => useEngineFailures.setState({ tabs: { [TAB]: true } }));
    expect(await screen.findByRole('status')).toHaveTextContent('新版對話引擎停止了');
    await user.click(screen.getByRole('button', { name: '以舊方式重新開啟' }));
    expect(onReopenOld).toHaveBeenCalledTimes(1);
  });
});
