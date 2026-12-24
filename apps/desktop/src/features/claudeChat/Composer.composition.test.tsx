import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { Composer } from './Composer';
import { forgetChat } from './chatTabs';
import { forgetDraft, readDraft, restoreDraft, setDraftText } from './draft/draftStore';
import { openPlayedChat, type PlayedChat } from './viewer/fixtures/playedChat';

vi.mock('@/ui/LiveRegion', () => ({ announce: vi.fn() }));
vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  inputTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => ''),
  terminalSizeOf: () => null,
}));
vi.mock('./worktree/worktreeLaunch', async (original) => ({
  ...(await original<typeof import('./worktree/worktreeLaunch')>()),
  worktreeToStart: vi.fn(async () => null),
}));
vi.mock('./worktree/worktreeActions', async (original) => ({
  ...(await original<typeof import('./worktree/worktreeActions')>()),
  dismissLaunchError: vi.fn(),
}));
vi.mock('./chatActions', () => ({
  stopTurn: vi.fn(),
  refreshUsage: vi.fn(),
  showChatPane: vi.fn(),
  refreshContext: vi.fn(),
  refreshMcp: vi.fn(),
  reconnectMcp: vi.fn(),
}));
vi.mock('./modeControl', () => ({ switchMode: vi.fn(), syncMode: vi.fn() }));

let TAB = '';
let chat: PlayedChat;

const field = () => screen.getByRole('textbox') as HTMLTextAreaElement;
const caret = () => [field().selectionStart, field().selectionEnd];

/** The input method leaves `value` in the field, the caret at `at`. */
function writes(value: string, at = value.length) {
  fireEvent.change(field(), { target: { value, selectionStart: at, selectionEnd: at } });
}

/** A message is back in the box, as after Stop or a send that failed. */
function comesBack(text: string) {
  act(() => {
    restoreDraft(TAB, { text, images: [], files: [] });
  });
}

async function mount() {
  const rendered = renderWithProviders(<Composer tabId={TAB} />);
  await screen.findByRole('textbox');
  return rendered;
}

describe('Composer, while an input method writes in it', () => {
  beforeEach(async () => {
    vi.clearAllMocks();
    chat = await openPlayedChat();
    TAB = chat.tabId;
  });

  afterEach(() => {
    forgetChat(TAB);
    releaseChatHost(TAB);
    useTerminalStore.getState().closeTab(TAB);
  });

  it('takes in what came back only once the word is chosen, and keeps both', async () => {
    await mount();
    fireEvent.compositionStart(field());
    writes('ni');
    comesBack('came back');
    expect(field()).toHaveValue('ni');
    expect(readDraft(TAB).text).toBe('came back\nni');
    writes('ni hao');
    expect(field()).toHaveValue('ni hao');
    expect(readDraft(TAB).text).toBe('came back\nni hao');
    // WebKit takes the letters away before it puts the word in their place.
    writes('');
    writes('你好');
    fireEvent.compositionEnd(field());
    expect(field()).toHaveValue('came back\n你好');
    expect(readDraft(TAB).text).toBe('came back\n你好');
  });

  it('keeps the caret behind a word chosen between others', async () => {
    setDraftText(TAB, 'a  b');
    await mount();
    fireEvent.compositionStart(field());
    writes('a ni b', 4);
    comesBack('came back');
    expect(caret()).toEqual([4, 4]);
    writes('a 你 b', 3);
    fireEvent.compositionEnd(field());
    expect(field()).toHaveValue('came back\na 你 b');
    const behind = 'came back\na 你'.length;
    expect(caret()).toEqual([behind, behind]);
  });

  it('lets a message that had gone after all leave once the word is chosen', async () => {
    setDraftText(TAB, 'gone\n');
    await mount();
    fireEvent.compositionStart(field());
    writes('gone\nni');
    act(() => setDraftText(TAB, 'ni'));
    expect(field()).toHaveValue('gone\nni');
    writes('gone\n你');
    fireEvent.compositionEnd(field());
    expect(field()).toHaveValue('你');
    expect(readDraft(TAB).text).toBe('你');
  });

  it('leaves the caret to it while a message taken back is still on its way', async () => {
    act(() => {
      chat.startTurn();
      chat.setQueue([{ id: 'q1', key: 'send-1', text: 'later', images: [], isFailed: false }]);
    });
    const { user } = await mount();
    writes('typed');
    let answer: (reply: unknown) => void = () => {};
    chat.fake.answer('chat.command', () => new Promise((resolve) => (answer = resolve)));
    await user.click(await screen.findByRole('button', { name: '收回' }));
    fireEvent.compositionStart(field());
    writes('nityped', 2);
    expect(caret()).toEqual([2, 2]);
    await act(async () => answer({ outcome: 'withdrawn', text: 'later', images: [] }));
    await waitFor(() => expect(readDraft(TAB).text).toBe('later\nnityped'));
    expect(field()).toHaveValue('nityped');
    expect(caret()).toEqual([2, 2]);
    writes('你typed', 1);
    fireEvent.compositionEnd(field());
    expect(field()).toHaveValue('later\n你typed');
    expect(caret()).toEqual(['later\n你'.length, 'later\n你'.length]);
  });

  it('leaves the caret to it when a message is taken back over its letters', async () => {
    act(() => {
      chat.startTurn();
      chat.setQueue([{ id: 'q1', key: 'send-1', text: 'later', images: [], isFailed: false }]);
    });
    await mount();
    fireEvent.compositionStart(field());
    writes('nityped', 2);
    const withdrawn = { outcome: 'withdrawn', text: 'later', images: [] };
    chat.fake.answer('chat.command', async () => withdrawn);
    fireEvent.click(await screen.findByRole('button', { name: '收回' }));
    await waitFor(() => expect(readDraft(TAB).text).toBe('later\nnityped'));
    expect(field()).toHaveValue('nityped');
    expect(caret()).toEqual([2, 2]);
  });

  it('sends what came back along, though the field does not show it yet', async () => {
    const { user } = await mount();
    fireEvent.compositionStart(field());
    writes('ni');
    comesBack('came back');
    await user.click(screen.getByRole('button', { name: '傳送' }));
    await waitFor(() => expect(chat.sent('send')).toMatchObject([{ text: 'came back\nni' }]));
    expect(field()).toHaveValue('');
  });

  it('is done with letters that went as the box was emptied, told so or not', async () => {
    await mount();
    fireEvent.compositionStart(field());
    writes('ni');
    act(() => forgetDraft(TAB));
    expect(field()).toHaveValue('');
    // Chrome sends no `compositionend` for them; what is typed next counts as typed.
    writes('／');
    expect(field()).toHaveValue('/');
  });
});
