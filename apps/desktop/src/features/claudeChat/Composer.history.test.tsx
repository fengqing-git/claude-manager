import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { PromptHistoryQuery } from '@/gen/proto';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { Composer } from './Composer';
import { useChatStore } from './chatStore';
import { forgetChat } from './chatTabs';
import { patchChat } from './chatTestKit';
import { readDraft } from './draft/draftStore';
import type { FileList } from './mention/fileList';
import { INSTANCE, SESSION } from './viewer/fixtures/daemonLog';
import { openPlayedChat, type PlayedChat } from './viewer/fixtures/playedChat';

const mocks = vi.hoisted(() => ({
  announce: vi.fn(),
  listFiles: vi.fn(
    async (_tabId: string, _query: string): Promise<FileList | null> => ({
      entries: [{ path: 'src/main.rs', isDir: false }],
      isPartial: false,
    }),
  ),
}));

vi.mock('@/ui/LiveRegion', () => ({ announce: mocks.announce }));
vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  inputTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => ''),
  terminalSizeOf: () => null,
}));
vi.mock('./mention/fileList', async (original) => ({
  ...(await original<typeof import('./mention/fileList')>()),
  listFiles: mocks.listFiles,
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

const PHOTO = '相片預覽';
const image = () => new File(['x'], 'x.png', { type: 'image/png' });
let TAB = '';
let chat: PlayedChat;
let asked: PromptHistoryQuery[] = [];

/** Claude Code's history for the tab's folder, as the daemon pages it: `pages` in turn. */
function history(...pages: string[][]) {
  chat.fake.answer('chat.promptHistory', (params) => {
    const query = params as PromptHistoryQuery;
    asked.push(query);
    const at = query.after === undefined ? 0 : Number(query.after);
    const prompts = pages[at] ?? [];
    return at + 1 < pages.length ? { prompts, next: String(at + 1) } : { prompts };
  });
}

const field = () => screen.getByRole('textbox') as HTMLTextAreaElement;
const up = (held: object = {}) => fireEvent.keyDown(field(), { key: 'ArrowUp', ...held });
const down = (held: object = {}) => fireEvent.keyDown(field(), { key: 'ArrowDown', ...held });
const settled = () => act(async () => {});
const waiting = () => useChatStore.getState().chats[TAB]?.waiting.length ?? 0;

/** Puts `value` in the box as typed, the caret at `caret`. */
function typed(value: string, caret = value.length) {
  fireEvent.change(field(), { target: { value } });
  field().setSelectionRange(caret, caret);
}

async function mount() {
  renderWithProviders(<Composer tabId={TAB} />);
  await screen.findByRole('textbox');
}

beforeEach(async () => {
  vi.clearAllMocks();
  toastQueue.clear();
  URL.createObjectURL = vi.fn(() => 'blob:preview');
  URL.revokeObjectURL = vi.fn();
  asked = [];
  chat = await openPlayedChat();
  TAB = chat.tabId;
});

afterEach(() => {
  forgetChat(TAB);
  releaseChatHost(TAB);
  useTerminalStore.getState().closeTab(TAB);
});

describe('Composer, ↑ and ↓ through the prompt history', () => {
  it('brings back the newest prompt from the first line, asking for this folder’s history once', async () => {
    history(['newest', 'older']);
    await mount();
    up();
    await waitFor(() => expect(field()).toHaveValue('newest'));
    expect(field().selectionStart).toBe('newest'.length);
    expect(asked).toEqual([{ instance: INSTANCE, folder: '/work', session: SESSION }]);
    up();
    expect(field()).toHaveValue('older');
    expect(asked).toHaveLength(1);
  });

  it('moves through the lines first: ↑ walks only from the first, ↓ only from the last', async () => {
    history(['first line\nsecond line', 'older']);
    await mount();
    typed('one\ntwo');
    up();
    down();
    await settled();
    expect(asked).toEqual([]);
    expect(field()).toHaveValue('one\ntwo');

    field().setSelectionRange(2, 2);
    up();
    await waitFor(() => expect(field()).toHaveValue('first line\nsecond line'));
    // The caret lands at the end, on the last line, as in the terminal: ↑ again moves it.
    up();
    expect(field()).toHaveValue('first line\nsecond line');
    field().setSelectionRange(3, 3);
    up();
    expect(field()).toHaveValue('older');
    down();
    expect(field()).toHaveValue('first line\nsecond line');
    // Down lands at the start: ↓ moves through the lines before it walks on.
    expect(field().selectionStart).toBe(0);
    down();
    expect(field()).toHaveValue('first line\nsecond line');
    field().setSelectionRange(field().value.length, field().value.length);
    down();
    expect(field()).toHaveValue('one\ntwo');
  });

  it('leaves the keys to an input method while it composes', async () => {
    history(['newest']);
    await mount();
    up({ isComposing: true });
    up({ keyCode: 229 });
    await settled();
    expect(asked).toEqual([]);
    expect(field()).toHaveValue('');
  });

  it('begins no walk with Shift, ⌥, ⌘ or Ctrl held, or while a suggestion shows', async () => {
    history(['newest']);
    await mount();
    for (const key of ['shiftKey', 'altKey', 'metaKey', 'ctrlKey']) up({ [key]: true });
    down();
    act(() => patchChat(TAB, { suggestion: 'run the tests' }));
    up();
    await settled();
    expect(asked).toEqual([]);
    expect(field()).toHaveValue('');
  });

  it('leaves the keys to the command menu while it is open', async () => {
    act(() =>
      chat.desktop({
        commands: [
          { name: 'compact', description: 'Compact' },
          { name: 'context', description: 'Context' },
        ],
      }),
    );
    history(['newest']);
    await mount();
    typed('/co');
    expect(screen.getByText('/context')).toBeInTheDocument();
    up();
    down();
    await settled();
    expect(asked).toEqual([]);
    expect(field()).toHaveValue('/co');
  });

  it('leaves the keys to the @ menu while it is open', async () => {
    history(['newest']);
    await mount();
    typed('@');
    await screen.findByRole('listbox', { name: '檔案' });
    up();
    down();
    await settled();
    expect(asked).toEqual([]);
    expect(field()).toHaveValue('@');
  });

  it('opens no command menu over a command it brought back, and walks on past it', async () => {
    act(() => chat.desktop({ commands: [{ name: 'compact', description: 'Compact' }] }));
    history(['/compact', 'older']);
    await mount();
    up();
    await waitFor(() => expect(field()).toHaveValue('/compact'));
    expect(screen.queryByRole('button', { name: '/compact' })).toBeNull();
    up();
    expect(field()).toHaveValue('older');
  });

  it('keeps the draft and its photo aside, and gives them back past the newest', async () => {
    history(['newest', 'older']);
    await mount();
    typed('half a thought');
    fireEvent.paste(field(), { clipboardData: { files: [image()] } });
    await screen.findByRole('img', { name: PHOTO });
    up();
    await waitFor(() => expect(field()).toHaveValue('newest'));
    expect(screen.queryByRole('img', { name: PHOTO })).toBeNull();
    up();
    down();
    down();
    expect(field()).toHaveValue('half a thought');
    expect(screen.getByRole('img', { name: PHOTO })).toBeInTheDocument();
    expect(field().selectionStart).toBe('half a thought'.length);
    expect(readDraft(TAB).images).toHaveLength(1);
  });

  it('takes waiting messages back first, and begins no walk while any wait', async () => {
    history(['newest']);
    act(() => chat.startTurn());
    await mount();
    typed('later');
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(waiting()).toBe(1));
    await settled();
    typed('typed meanwhile');
    up();
    await settled();
    expect(field()).toHaveValue('typed meanwhile');
    typed('');
    up();
    await waitFor(() => expect(field()).toHaveValue('later'));
    await waitFor(() => expect(waiting()).toBe(0));
    expect(asked).toEqual([]);
    field().setSelectionRange(0, 0);
    up();
    await waitFor(() => expect(field()).toHaveValue('newest'));
  });

  it('asks for the next page only on reaching the end of those loaded', async () => {
    const first = Array.from({ length: 25 }, (_, index) => `p${index}`);
    history(first, ['p25']);
    await mount();
    up();
    await waitFor(() => expect(field()).toHaveValue('p0'));
    for (let index = 1; index < 25; index++) up();
    expect(field()).toHaveValue('p24');
    expect(asked).toHaveLength(1);
    up();
    await waitFor(() => expect(field()).toHaveValue('p25'));
    expect(asked.map((query) => query.after)).toEqual([undefined, '1']);
    up();
    await settled();
    expect(field()).toHaveValue('p25');
    expect(asked).toHaveLength(2);
  });

  it('sends a prompt it brought back, then gives the draft back', async () => {
    history(['fix the README']);
    await mount();
    typed('draft');
    up();
    await waitFor(() => expect(field()).toHaveValue('fix the README'));
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(chat.sent('send')).toEqual([
        { kind: 'send', text: 'fix the README', images: [], when: 'queue' },
      ]),
    );
    await waitFor(() => expect(field()).toHaveValue('draft'));
  });

  it('changes nothing when the history cannot be read', async () => {
    await mount();
    typed('draft');
    up();
    await settled();
    expect(field()).toHaveValue('draft');
  });
});
