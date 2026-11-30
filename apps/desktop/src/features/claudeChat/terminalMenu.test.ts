import { afterEach, describe, expect, it, vi } from 'vitest';
import { inputTerminal } from '@/features/terminal/terminalRegistry';
import { type ChatItem, type ChatState, INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';
import { closeTerminalMenu, holderOf, noteDialogRefusal } from './terminalMenu';
import { tryDesktop } from './viewer/daemonCommands';
import { noteEngine } from './viewer/engineSwitch';

vi.mock('@/features/terminal/terminalRegistry', () => ({ inputTerminal: vi.fn() }));
vi.mock('./viewer/daemonCommands', () => ({ tryDesktop: vi.fn() }));

const idle: ChatState = { ...INITIAL_CHAT, phase: 'active', pane: 'chat' };
const card: ChatItem = {
  kind: 'request',
  id: 'request-q1',
  request: 'question',
  tool: 'AskUserQuestion',
  input: {},
  state: 'pending',
} as ChatItem;

function put(chat: ChatState) {
  useChatStore.setState({ chats: { tab: chat } });
}

afterEach(() => {
  vi.mocked(inputTerminal).mockClear();
  vi.mocked(tryDesktop).mockReset();
  noteEngine('tab', 'app');
  useChatStore.setState({ chats: {} });
});

describe('what holds the terminal when its box turned a message away', () => {
  it('is a menu only when no card, question, confirmation or turn waits there', () => {
    expect(holderOf(idle)).toBe('menu');
    expect(holderOf({ ...idle, items: [card] })).toBe('card');
    expect(holderOf({ ...idle, attention: { reason: 'question', message: 'Which?' } })).toBe(
      'card',
    );
    expect(holderOf({ ...idle, switchingModel: 'sonnet' })).toBe('confirmation');
    expect(holderOf({ ...idle, modelRead: 'reading' })).toBe('confirmation');
    expect(holderOf({ ...idle, isRunning: true })).toBe('turn');
  });

  it('notes a menu on the app’s own engine only when that is what it can be', () => {
    put(idle);
    noteDialogRefusal('tab');
    expect(useChatStore.getState().chats.tab?.terminalMenu).toBe(true);
    put({ ...idle, items: [card] });
    noteDialogRefusal('tab');
    expect(useChatStore.getState().chats.tab?.terminalMenu).toBe(false);
  });
});

describe('closing the menu', () => {
  it('presses Esc in the terminal for a menu, on the app’s own engine', async () => {
    put({ ...idle, terminalMenu: true });
    expect(await closeTerminalMenu('tab')).toBe('closed');
    expect(inputTerminal).toHaveBeenCalledWith('tab', '\x1b');
    expect(useChatStore.getState().chats.tab?.terminalMenu).toBe(false);
  });

  it('never presses Esc where a card waits: Esc would decline it', async () => {
    put({ ...idle, terminalMenu: true, items: [card] });
    expect(await closeTerminalMenu('tab')).toBe('answerThere');
    expect(inputTerminal).not.toHaveBeenCalled();
  });

  it('asks the daemon on its engine, and reads its refusals', async () => {
    noteEngine('tab', 'daemon');
    put({ ...idle, terminalMenu: true });
    vi.mocked(tryDesktop).mockResolvedValueOnce({ key: 'k1' });
    expect(await closeTerminalMenu('tab')).toBe('closed');
    expect(tryDesktop).toHaveBeenCalledWith('tab', 'menu', { kind: 'closeMenu' });
    vi.mocked(tryDesktop).mockResolvedValueOnce({
      error: { code: 'busy', message: 'a card waits', params: { reason: 'inTerminal' } },
    });
    expect(await closeTerminalMenu('tab')).toBe('answerThere');
    vi.mocked(tryDesktop).mockResolvedValueOnce({
      error: { code: 'not_found', message: 'no menu' },
    });
    expect(await closeTerminalMenu('tab')).toBe('gone');
    expect(inputTerminal).not.toHaveBeenCalled();
  });
});
