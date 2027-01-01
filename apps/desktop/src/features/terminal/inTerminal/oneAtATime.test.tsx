import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatState } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { apiError } from '@/ipc/errors';
import type { ChatHostEndedBy, Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { BesideSwitch } from '../BesideSwitch';
import { goBackToChat, goOnInTerminal } from '../besideChat';
import { holdChatHost, resetChatHosts } from '../chatHosts';
import { fakeClient, liveHost } from '../heldTestKit';
import { type TerminalTab, useTerminalStore } from '../terminalStore';
import { takeAgreement } from './agreement';
import { ConversationEnd } from './ConversationEnd';
import { useStopAsk } from './workToStop';

vi.mock('@/features/claudeChat/kit/isShown', () => ({ isShown: () => true }));
vi.mock('../terminalRegistry', () => ({ disposeTerminal: () => {}, readTerminalTail: () => '' }));

const APP = '/Users/me/app';
const SESSION = '0f8fad5b-d9cb-469f-a165-70867728950e';
const store = () => useTerminalStore.getState();
const shown = () => store().tabs[store().active[1] ?? ''] as TerminalTab;
const order = () => store().order[1] ?? [];

function openChat(chat: Partial<ChatState> = {}, provider: Provider = 'antigravity'): string {
  const id = store().openTab(1, 'claude', APP, { chat: true, provider });
  store().updateTab(id, { phase: 'ready' });
  showChat(id, {
    sessionId: SESSION,
    items: [{ kind: 'user', id: 'said', text: 'hello', images: [] }],
    ...chat,
  });
  holdChatHost(id, liveHost({ id }, { provider }), fakeClient().client);
  return id;
}

/** The background service says that the chat's programs ended, and why. */
function ends(id: string, endedBy: ChatHostEndedBy): void {
  const provider = store().tabs[id]?.provider;
  const over = liveHost({ id }, { provider, state: { kind: 'ended', endedBy } });
  act(() => {
    store().updateTab(id, { phase: 'exited' });
    holdChatHost(id, over, fakeClient().client);
  });
}

const reopen = vi.fn();

/** What stands where the chat's message box was. */
function End({ id, isRunning = true }: { id: string; isRunning?: boolean }) {
  const tab = useTerminalStore((state) => state.tabs[id]);
  if (!tab) return null;
  return (
    <ConversationEnd
      tab={tab}
      otherwise={() => <p>it is over</p>}
      isRunning={isRunning}
      onReopen={reopen}
      onClose={() => {}}
    />
  );
}

function Bar() {
  const tab = useTerminalStore((state) => state.tabs[state.active[1] ?? '']);
  return tab ? <BesideSwitch tab={tab} /> : null;
}

beforeEach(() => {
  reopen.mockClear();
});

afterEach(() => {
  store().closeAll();
  resetChatHosts();
  useChatStore.setState({ chats: {} });
  useStopAsk.setState({ tabId: null });
});

describe('going on in a terminal with a conversation that is open in one place at a time', () => {
  it('goes at once while nothing is cut off', () => {
    const chat = openChat();
    goOnInTerminal(chat);
    expect(shown().continues).toMatchObject({ provider: 'antigravity', session: SESSION });
    expect(takeAgreement(shown().id), 'nobody was asked').toEqual({});
  });

  it('asks first while it answers, saying what stops; a no leaves everything as it was', async () => {
    const chat = openChat({ isRunning: true, turnStartedAt: 0 });
    const { user, unmount } = renderWithProviders(<Bar />);
    await user.click(await screen.findByRole('button', { name: '在終端機繼續' }));
    expect(order(), 'no terminal yet').toEqual([chat]);
    expect(await screen.findByText('Antigravity 正在回覆這段對話')).toBeInTheDocument();
    expect(screen.getByText('沒寫完的回覆會斷在這裡。')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(order()).toEqual([chat]);

    await user.click(await screen.findByRole('button', { name: '在終端機繼續' }));
    await user.click(await screen.findByRole('button', { name: '停下，到終端機繼續' }));
    expect(shown().continues?.session).toBe(SESSION);
    expect(takeAgreement(shown().id)).toEqual({ stopsWork: true });
    expect(takeAgreement(shown().id), 'said once').toEqual({});
    unmount();
  });

  it('asks nobody of an agent that shares its conversations', () => {
    const chat = openChat({ isRunning: true, turnStartedAt: 0 }, 'codex');
    goOnInTerminal(chat);
    expect(shown().continues?.provider).toBe('codex');
    expect(takeAgreement(shown().id)).toEqual({});
  });

  it('asks as well where only the background service knew of the work', async () => {
    const chat = openChat();
    goOnInTerminal(chat);
    const refused = shown().id;
    const atWork = { place: 'linux', provider: 'Antigravity', atWork: 'true' };
    act(() =>
      store().updateTab(refused, {
        phase: 'failed',
        error: apiError('conversation_in_use', 'the app is at work on it', atWork),
      }),
    );
    const { user, unmount } = renderWithProviders(<Bar />);
    expect(await screen.findByText('這段對話還在忙')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '停下，到終端機繼續' }));
    expect(order()).toEqual([chat, shown().id]);
    expect(shown().id).not.toBe(refused);
    expect(takeAgreement(shown().id)).toEqual({ stopsWork: true });
    unmount();
  });
});

describe('the chat meanwhile', () => {
  it('says where it goes on, and brings it back once the terminal let go of it', async () => {
    const chat = openChat();
    goOnInTerminal(chat);
    const terminal = shown().id;
    ends(chat, 'terminal');
    const { user, unmount } = renderWithProviders(<End id={chat} />);
    expect(await screen.findByText('正在終端機裡繼續')).toBeInTheDocument();
    expect(screen.queryByText('it is over')).toBeNull();

    await user.click(screen.getByRole('button', { name: '回到對話' }));
    expect(shown().id).toBe(chat);
    expect(order(), 'the terminal is closed').toEqual([chat]);
    expect(store().tabs[terminal]).toBeUndefined();
    expect(await screen.findByText('正在回到對話…')).toBeInTheDocument();
    expect(reopen, 'its agy is still there').not.toHaveBeenCalled();
    ends(chat, 'exited');
    expect(reopen).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('offers no terminal while one outside this window has it, and does again after', async () => {
    const chat = openChat();
    const { unmount } = renderWithProviders(<Bar />);
    expect(await screen.findByRole('button', { name: '在終端機繼續' })).toBeInTheDocument();
    ends(chat, 'terminal');
    expect(screen.queryByRole('button', { name: '在終端機繼續' })).toBeNull();
    ends(chat, 'exited');
    expect(screen.getByRole('button', { name: '在終端機繼續' })).toBeInTheDocument();
    unmount();
  });

  it('comes back by itself when the terminal ends by itself, wherever that was', async () => {
    const chat = openChat();
    ends(chat, 'terminal');
    const { unmount } = renderWithProviders(<End id={chat} />);
    expect(await screen.findByText(/它開在這個視窗以外的終端機裡/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '回到對話' })).toBeNull();
    ends(chat, 'exited');
    expect(reopen).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('does not when that would send something, or start the account', async () => {
    const chat = openChat();
    ends(chat, 'terminal');
    act(() => patchChat(chat, { waiting: [{ id: 'q1', text: 'and then?' }] as never }));
    const waiting = renderWithProviders(<End id={chat} />);
    expect(await screen.findByText(/排隊的訊息，回來以後會送出/)).toBeInTheDocument();
    expect(screen.queryByText(/自動接上/), 'it will not').toBeNull();
    expect(screen.getByText(/就能從這裡繼續/)).toBeInTheDocument();
    ends(chat, 'exited');
    expect(reopen).not.toHaveBeenCalled();
    expect(await screen.findByText('it is over')).toBeInTheDocument();
    waiting.unmount();

    act(() => patchChat(chat, { waiting: [] }));
    const stopped = renderWithProviders(<End id={chat} isRunning={false} />);
    expect(await screen.findByText('it is over')).toBeInTheDocument();
    expect(reopen).not.toHaveBeenCalled();
    stopped.unmount();
  });

  it('is over as any other where it was in no terminal', async () => {
    for (const provider of ['claude', 'codex', 'antigravity'] as const) {
      const chat = openChat({}, provider);
      ends(chat, 'exited');
      const { unmount } = renderWithProviders(<End id={chat} />);
      expect(await screen.findByText('it is over'), provider).toBeInTheDocument();
      expect(reopen, provider).not.toHaveBeenCalled();
      unmount();
      store().closeTab(chat);
    }
  });
});

describe('the terminal', () => {
  it('leads back to the chat by itself once the person quit it there', async () => {
    const chat = openChat();
    goOnInTerminal(chat);
    const terminal = shown().id;
    store().updateTab(terminal, { phase: 'ready' });
    ends(chat, 'terminal');
    const { unmount } = renderWithProviders(<Bar />);
    await screen.findByRole('button', { name: '回到對話' });
    act(() => store().updateTab(terminal, { phase: 'exited', exitCode: 0 }));
    expect(order()).toEqual([chat]);
    expect(shown().id).toBe(chat);
    unmount();
  });

  it.each([
    ['failed', { exitCode: 1 }],
    ['stopped with its account', { exitCode: 0, endedByStop: true }],
  ])('stays for what it says when it %s', async (_, how) => {
    const chat = openChat();
    goOnInTerminal(chat);
    const terminal = shown().id;
    ends(chat, 'terminal');
    const { unmount } = renderWithProviders(<Bar />);
    await screen.findByRole('button', { name: '回到對話' });
    act(() => store().updateTab(terminal, { phase: 'exited', ...how }));
    expect(shown().id).toBe(terminal);
    unmount();
  });

  it('opens the chat again where that was closed, and goes', () => {
    const chat = openChat();
    goOnInTerminal(chat);
    const terminal = shown().id;
    store().closeTab(chat);
    goBackToChat(terminal);
    expect(shown()).toMatchObject({ chat: true, provider: 'antigravity', resume: SESSION });
    expect(order()).toEqual([shown().id]);
  });
});
