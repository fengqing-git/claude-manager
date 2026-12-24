import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { createRef } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { Composer, type ComposerHandle } from './Composer';
import type { QueuedPrompt } from './chatModel';
import { useChatStore } from './chatStore';
import { forgetChat } from './chatTabs';
import { patchChat, showChat } from './chatTestKit';
import { readDraft } from './draft/draftStore';
import { switchMode } from './modeControl';
import { openPlayedChat, type PlayedChat } from './viewer/fixtures/playedChat';
import type { WorktreeLaunch } from './worktree/worktreeModel';

const mocks = vi.hoisted(() => ({
  stopTurn: vi.fn(),
  showChatPane: vi.fn(),
  announce: vi.fn(),
  worktreeToStart: vi.fn(
    async (
      _tabId: string,
    ): Promise<{ launch: WorktreeLaunch } | { problem: 'invalid' | 'dots' } | null> => null,
  ),
  launchInWorktree: vi.fn((..._args: unknown[]) => true),
  waitForPrompt: vi.fn(async (_tabId: string) => true),
  focusWorktreeName: vi.fn(),
  dismissLaunchError: vi.fn(),
}));

vi.mock('@/ui/LiveRegion', () => ({ announce: mocks.announce }));
vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  inputTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => ''),
  terminalSizeOf: () => null,
}));
vi.mock('./worktree/worktreeLaunch', async (original) => ({
  ...(await original<typeof import('./worktree/worktreeLaunch')>()),
  worktreeToStart: mocks.worktreeToStart,
  launchInWorktree: mocks.launchInWorktree,
  waitForPrompt: mocks.waitForPrompt,
}));
vi.mock('./worktree/worktreeActions', async (original) => ({
  ...(await original<typeof import('./worktree/worktreeActions')>()),
  focusWorktreeName: mocks.focusWorktreeName,
  dismissLaunchError: mocks.dismissLaunchError,
}));
vi.mock('./chatActions', () => ({
  stopTurn: mocks.stopTurn,
  refreshUsage: vi.fn(),
  showChatPane: mocks.showChatPane,
  refreshContext: vi.fn(),
  refreshMcp: vi.fn(),
  reconnectMcp: vi.fn(),
}));
vi.mock('./modeControl', () => ({ switchMode: vi.fn(), syncMode: vi.fn() }));

let TAB = '';
let chat: PlayedChat;
const image = () => new File(['x'], 'x.png', { type: 'image/png' });
const PHOTO = '相片預覽';
const LATER: QueuedPrompt = { id: 'q1', text: 'later', images: [], state: 'waiting' };

/** A tab on a stand-in for the daemon, idle, with nothing typed. */
async function freshChat() {
  vi.clearAllMocks();
  toastQueue.clear();
  URL.createObjectURL = vi.fn(() => 'blob:preview');
  URL.revokeObjectURL = vi.fn();
  chat = await openPlayedChat();
  TAB = chat.tabId;
}

afterEach(() => {
  forgetChat(TAB);
  releaseChatHost(TAB);
  useTerminalStore.getState().closeTab(TAB);
});

const startTurn = () => act(() => chat.startTurn());
const sends = () => chat.sent('send');

const waiting = (): readonly QueuedPrompt[] => useChatStore.getState().chats[TAB]?.waiting ?? [];

describe('Composer panels', () => {
  beforeEach(freshChat);

  it.each([
    ['mode', /手動核准/],
    ['model', /Opus 5\.5/],
  ])('closes the %s panel on Esc', async (_name, label) => {
    const { user } = renderWithProviders(<Composer tabId={TAB} />);
    await user.click(await screen.findByRole('button', { name: label }));
    await screen.findByRole('menu');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
  });

  it('closes a panel when the person clicks outside it', async () => {
    const { user } = renderWithProviders(<Composer tabId={TAB} />);
    await user.click(await screen.findByRole('button', { name: /手動核准/ }));
    await screen.findByRole('menu');
    await user.click(document.body);
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
  });
});

describe('Composer', () => {
  beforeEach(freshChat);

  const field = () => screen.getByRole('textbox');

  it('leaves what is typed as typed: no capitals, corrections or spelling marks', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    const box = await screen.findByRole('textbox');
    expect(box).toHaveAttribute('autocapitalize', 'off');
    expect(box).toHaveAttribute('autocorrect', 'off');
    expect(box).toHaveAttribute('spellcheck', 'false');
  });

  it('does not send on the Enter that confirms a Chinese candidate', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: 'ni' } });
    fireEvent.keyDown(field(), { key: 'Enter', isComposing: true });
    fireEvent.keyDown(field(), { key: 'Enter', metaKey: true, keyCode: 229 });
    expect(sends()).toEqual([]);
  });

  it('sends on Enter and clears, and keeps a new line on Shift+Enter', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: ' hello ' } });
    fireEvent.keyDown(field(), { key: 'Enter', shiftKey: true });
    expect(sends()).toEqual([]);
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(sends()).toEqual([{ kind: 'send', text: 'hello', images: [], when: 'queue' }]),
    );
    await waitFor(() => expect(field()).toHaveValue(''));
    // Whatever kept the last worktree from being made is said and done with.
    await waitFor(() => expect(mocks.dismissLaunchError).toHaveBeenCalledWith(TAB));
  });

  it('says, while the box holds a ! command, that it is not run from here', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: '!git status' } });
    expect(screen.getByText(/這裡不會執行 ! 指令/)).toBeInTheDocument();
    fireEvent.change(field(), { target: { value: 'git status' } });
    expect(screen.queryByText(/這裡不會執行 ! 指令/)).toBeNull();
  });

  it('sends on ⌘↩ just as on Enter while Claude is idle', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: 'hello' } });
    fireEvent.keyDown(field(), { key: 'Enter', metaKey: true });
    await waitFor(() => expect(sends()).toMatchObject([{ text: 'hello', when: 'now' }]));
    expect(mocks.stopTurn).not.toHaveBeenCalled();
    expect(chat.sent('stop')).toEqual([]);
  });

  it('keeps the message when sending fails', async () => {
    chat.failImages();
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: 'keep me' } });
    fireEvent.paste(field(), { clipboardData: { files: [image()] } });
    await screen.findByRole('img', { name: PHOTO });
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(chat.fake.sent('chat.addImage')).toHaveLength(1));
    expect(sends()).toEqual([]);
    await waitFor(() => expect(field()).toHaveValue('keep me'));
    expect(screen.getByRole('img', { name: PHOTO })).toBeInTheDocument();
  });

  it('leaves Esc to the chat panel, which knows what else is open', async () => {
    startTurn();
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.keyDown(field(), { key: 'Escape' });
    expect(mocks.stopTurn).not.toHaveBeenCalled();
  });

  it('takes pasted images, sends them, and lets one go before sending', async () => {
    let made = 0;
    URL.createObjectURL = vi.fn(() => `blob:preview-${++made}`);
    const letGo = () => vi.mocked(URL.revokeObjectURL).mock.calls.flat();
    const { user } = renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.paste(field(), { clipboardData: { files: [image()] } });
    const pasted = await screen.findByRole('img', { name: PHOTO });
    expect(pasted).toHaveAttribute('src', 'blob:preview-1');
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(sends()).toMatchObject([{ text: '', images: ['img-1'] }]));
    expect(chat.fake.sent('chat.addImage')).toMatchObject([{ data: 'eA==' }]);
    expect(screen.queryByRole('img', { name: PHOTO })).toBeNull();
    // The conversation shows a sent image from a copy of its own, the second.
    await waitFor(() => expect(letGo()).toEqual(['blob:preview-1']));

    fireEvent.paste(field(), { clipboardData: { files: [image()] } });
    const next = await screen.findByRole('img', { name: PHOTO });
    expect(next).toHaveAttribute('src', 'blob:preview-3');
    await user.click(screen.getByRole('button', { name: '移除相片' }));
    expect(screen.queryByRole('img', { name: PHOTO })).toBeNull();
    expect(letGo()).toEqual(['blob:preview-1', 'blob:preview-3']);
  });

  it('leaves pasted words to the field', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.paste(field(), { clipboardData: { files: [] } });
    expect(screen.queryByRole('img', { name: PHOTO })).toBeNull();
  });

  it.each(['/context', '/usage'])('answers %s with the usage panel', async (command) => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: command } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(await screen.findByRole('dialog')).toHaveTextContent('用量');
    expect(sends()).toEqual([]);
    expect(screen.getByRole('textbox', { hidden: true })).toHaveValue('');
  });

  it.each(['/effort high', '/model opus', '/context why is it so full'])(
    'sends %s to Claude Code, words and all, instead of opening a panel',
    async (command) => {
      renderWithProviders(<Composer tabId={TAB} />);
      await screen.findByRole('textbox');
      fireEvent.change(field(), { target: { value: command } });
      fireEvent.keyDown(field(), { key: 'Enter' });
      await waitFor(() =>
        expect(sends()).toEqual([{ kind: 'send', text: command, images: [], when: 'queue' }]),
      );
      expect(screen.queryByRole('dialog')).toBeNull();
      expect(screen.queryByRole('menu')).toBeNull();
    },
  );

  it('runs the effect around the box when Ultracode turns on', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    const box = (await screen.findByRole('textbox')).closest('[data-field-row]') as HTMLElement;
    expect(box).not.toHaveAttribute('data-flash');
    act(() => patchChat(TAB, { isUltracode: true }));
    expect(box).toHaveAttribute('data-flash');
  });

  it('offers slash commands: Tab completes the highlighted one, Enter sends it', async () => {
    act(() =>
      chat.desktop({
        commands: [
          { name: 'compact', description: 'Compact' },
          { name: 'review', description: 'Review' },
        ],
      }),
    );
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: '/com' } });
    expect(screen.getByText('/compact')).toBeInTheDocument();
    expect(screen.queryByText('/review')).toBeNull();
    fireEvent.keyDown(field(), { key: 'Tab' });
    expect(field()).toHaveValue('/compact ');
    fireEvent.change(field(), { target: { value: '/com' } });
    // One that only confirms what an input method composes is no Enter yet.
    fireEvent.keyDown(field(), { key: 'Enter', isComposing: true });
    fireEvent.keyDown(field(), { key: 'Enter', keyCode: 229 });
    expect(field()).toHaveValue('/com');
    expect(sends()).toEqual([]);
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(sends()).toMatchObject([{ text: '/compact' }]));
    expect(field()).toHaveValue('');
  });

  it('waits for the words of a command that needs them, and sends it with them', async () => {
    act(() => chat.desktop({ commands: [{ name: 'btw', description: 'By the way' }] }));
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: '/bt' } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(field()).toHaveValue('/btw ');
    expect((field() as HTMLTextAreaElement).selectionStart).toBe('/btw '.length);
    expect(sends()).toEqual([]);
    fireEvent.change(field(), { target: { value: '/btw what is this' } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(sends()).toMatchObject([{ text: '/btw what is this' }]));
  });

  it('reads the full-width ／ of a Chinese input method as /, once it is done composing', async () => {
    act(() => chat.desktop({ commands: [{ name: 'compact', description: 'Compact' }] }));
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.compositionStart(field());
    fireEvent.change(field(), { target: { value: '／' } });
    expect(field()).toHaveValue('／');
    fireEvent.compositionEnd(field());
    expect(field()).toHaveValue('/');
    expect((field() as HTMLTextAreaElement).selectionStart).toBe(1);
    expect(screen.getByText('/compact')).toBeInTheDocument();
    // Typed outright, with no candidate to choose, it turns at once.
    fireEvent.change(field(), { target: { value: '' } });
    fireEvent.change(field(), { target: { value: '／comp' } });
    expect(field()).toHaveValue('/comp');
    expect(readDraft(TAB).text).toBe('/comp');
  });

  /** `attached` and `words` in the box, then the ＋ menu's slash commands. */
  async function slashFromPlus({ attached = image(), words = 'look at this' } = {}) {
    act(() =>
      chat.desktop({
        commands: [
          { name: 'compact', description: 'Compact' },
          { name: 'context', description: 'Context' },
        ],
      }),
    );
    const { user } = renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.paste(field(), { clipboardData: { files: [attached] } });
    await waitFor(() => {
      const { images, files } = readDraft(TAB);
      expect([...images, ...files]).toHaveLength(1);
    });
    fireEvent.change(field(), { target: { value: words } });
    await user.click(screen.getByRole('button', { name: '新增內容' }));
    await user.click(await screen.findByRole('menuitem', { name: '斜線指令' }));
    await waitFor(() => expect(field()).toHaveValue(words === '' ? '/' : `/ ${words}`));
    await waitFor(() => expect(field()).toHaveFocus());
    expect((field() as HTMLTextAreaElement).selectionStart).toBe(1);
    expect(screen.getByText('/compact')).toBeInTheDocument();
  }

  it('keeps what is typed behind a command taken from the ＋ menu', async () => {
    await slashFromPlus();
    fireEvent.keyDown(field(), { key: 'ArrowDown' });
    fireEvent.keyDown(field(), { key: 'Tab' });
    expect(field()).toHaveValue('/context look at this');
    expect((field() as HTMLTextAreaElement).selectionStart).toBe('/context '.length);
    expect(screen.getByRole('img', { name: PHOTO })).toBeInTheDocument();
    expect(sends()).toEqual([]);
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(sends()).toMatchObject([{ text: '/context look at this', images: ['img-1'] }]),
    );
  });

  it('gives the words to no command on Enter before one is named, then sends them with it', async () => {
    await slashFromPlus();
    fireEvent.keyDown(field(), { key: 'Enter' });
    // What is sent leaves the box a moment later.
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
    expect(field()).toHaveValue('/compact look at this');
    expect(sends()).toEqual([]);
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(sends()).toMatchObject([{ text: '/compact look at this', images: ['img-1'] }]),
    );
    expect(field()).toHaveValue('');
  });

  it.each([
    ['photo', image(), () => screen.getByRole('img', { name: PHOTO })],
    [
      'file',
      new File(['pdf'], 'report.pdf', { type: 'application/pdf' }),
      () => screen.getByText('report.pdf'),
    ],
  ])('gives a %s with no words to no command on Enter either', async (_kind, attached, shown) => {
    await slashFromPlus({ attached, words: '' });
    fireEvent.keyDown(field(), { key: 'Enter' });
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
    expect(field()).toHaveValue('/compact ');
    expect(shown()).toBeInTheDocument();
    expect(sends()).toEqual([]);
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(sends()).toMatchObject([{ text: expect.stringMatching(/^\/compact/) }]),
    );
    expect(field()).toHaveValue('');
  });

  it('gives what is typed back as it was when no command is taken', async () => {
    await slashFromPlus();
    fireEvent.keyDown(field(), { key: 'Escape' });
    expect(field()).toHaveValue('look at this');
    expect(screen.queryByText('/compact')).toBeNull();
    expect(screen.getByRole('img', { name: PHOTO })).toBeInTheDocument();
  });

  it('leaves Shift+Tab to the mode switch with slash commands listed, as the CLI does', async () => {
    act(() => chat.desktop({ commands: [{ name: 'context', description: 'Context' }] }));
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: '/con' } });
    fireEvent.keyDown(field(), { key: 'Tab', shiftKey: true });
    expect(field()).toHaveValue('/con');
    expect(switchMode).toHaveBeenCalledWith(TAB, 'acceptEdits');
  });

  it('steps on from no mode on Shift+Tab until the CLI’s own is known', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    act(() => patchChat(TAB, { isModeKnown: false }));
    fireEvent.keyDown(field(), { key: 'Tab', shiftKey: true });
    expect(switchMode).not.toHaveBeenCalled();
    act(() => patchChat(TAB, { isModeKnown: true, mode: 'plan' }));
    fireEvent.keyDown(field(), { key: 'Tab', shiftKey: true });
    expect(switchMode).toHaveBeenCalledWith(TAB, 'auto');
  });
});

describe('Composer, the draft', () => {
  beforeEach(freshChat);

  it('is still there, caret at its end, after the view is gone and back', async () => {
    const first = renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'half a thought' } });
    fireEvent.paste(screen.getByRole('textbox'), { clipboardData: { files: [image()] } });
    await screen.findByRole('img', { name: PHOTO });
    first.unmount();
    // Leaving the view lets nothing go: the tab still holds the photo.
    expect(URL.revokeObjectURL).not.toHaveBeenCalled();

    renderWithProviders(<Composer tabId={TAB} />);
    const box = await screen.findByRole('textbox');
    expect(box).toHaveValue('half a thought');
    expect(box).toHaveFocus();
    expect((box as HTMLTextAreaElement).selectionStart).toBe('half a thought'.length);
    expect(screen.getByRole('img', { name: PHOTO })).toHaveAttribute('src', 'blob:preview');
  });

  it('belongs to its own tab', async () => {
    showChat('other');
    const first = renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'for this tab' } });
    first.unmount();
    renderWithProviders(<Composer tabId="other" />);
    expect(await screen.findByRole('textbox')).toHaveValue('');
    expect(readDraft(TAB).text).toBe('for this tab');
  });
});

describe('Composer while Claude is busy', () => {
  beforeEach(freshChat);

  const field = () => screen.getByRole('textbox');
  const list = () => screen.getByRole('region', { name: '等待中的訊息' });

  async function busyComposer() {
    startTurn();
    const rendered = renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    return rendered;
  }

  /** Types `text`, presses Enter, and waits until the box can take the next one. */
  async function queue(text: string) {
    const before = waiting().length;
    fireEvent.change(field(), { target: { value: text } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(waiting().length).toBeGreaterThan(before));
    await act(async () => {});
  }

  it('turns Send into Stop while Claude works and nothing is typed, in the same place', async () => {
    const { user } = await busyComposer();
    const button = screen.getByRole('button', { name: '停止' });
    expect(button).toHaveAttribute('data-kind', 'stop');
    expect(button).toBeEnabled();
    // One button, never two side by side.
    expect(screen.queryByRole('button', { name: '排入等待' })).toBeNull();
    await user.click(button);
    expect(mocks.stopTurn).toHaveBeenCalledTimes(1);
    expect(mocks.stopTurn).toHaveBeenCalledWith(TAB);

    act(() => chat.endTurn());
    expect(screen.queryByRole('button', { name: '停止' })).toBeNull();
    // Back to Send, resting until something is typed.
    expect(screen.getByRole('button', { name: '傳送' })).toBe(button);
    expect(button).toBeDisabled();
  });

  it('is Send for what is typed meanwhile, and Stop again once the box is empty', async () => {
    const { user } = await busyComposer();
    const button = screen.getByRole('button', { name: '停止' });
    act(() => button.focus());
    fireEvent.change(field(), { target: { value: 'more' } });
    // The same button, focus and all: only its name, look and action change.
    expect(screen.getByRole('button', { name: '排入等待' })).toBe(button);
    expect(button).toHaveAttribute('data-kind', 'send');
    expect(button).toBeEnabled();
    expect(button).toHaveFocus();
    expect(screen.queryByRole('button', { name: '停止' })).toBeNull();
    await user.click(button);
    await waitFor(() => expect(waiting().map((entry) => entry.text)).toEqual(['more']));
    expect(mocks.stopTurn).not.toHaveBeenCalled();
    // Sent, the box is empty again: Stop is back, once the moment after the send has passed.
    await waitFor(() => expect(screen.getByRole('button', { name: '停止' })).toBe(button), {
      timeout: 2000,
    });

    fireEvent.change(field(), { target: { value: '   ' } });
    // Blanks are not a message, but they are something typed: Send, resting.
    expect(screen.getByRole('button', { name: '排入等待' })).toBeDisabled();
    fireEvent.change(field(), { target: { value: '' } });
    expect(screen.getByRole('button', { name: '停止' })).toBeEnabled();
  });

  it('stays Send a moment after a send, so a double click never stops the turn', async () => {
    const { user } = await busyComposer();
    fireEvent.change(field(), { target: { value: 'more' } });
    const button = screen.getByRole('button', { name: '排入等待' });
    await user.click(button);
    await waitFor(() => expect(waiting().map((entry) => entry.text)).toEqual(['more']));
    // The second click of a double click, a moment later, lands on a resting Send.
    await new Promise((resolve) => setTimeout(resolve, 120));
    expect(button).toHaveAttribute('data-kind', 'send');
    expect(button).toBeDisabled();
    fireEvent.click(button);
    expect(mocks.stopTurn).not.toHaveBeenCalled();
    // Then it is Stop again, and stops.
    await waitFor(() => expect(button).toHaveAttribute('data-kind', 'stop'), { timeout: 2000 });
    await user.click(button);
    expect(mocks.stopTurn).toHaveBeenCalledWith(TAB);
  });

  it('keeps ＋ and the one button on the text’s line in the box, and what governs it under the box', async () => {
    await busyComposer();
    const line = field().closest('[data-field-row]') as HTMLElement;
    for (const name of ['新增內容', '停止']) {
      expect(within(line).getByRole('button', { name })).toBeInTheDocument();
    }
    // ＋ before the text, Stop and Send after it.
    const plus = within(line).getByRole('button', { name: '新增內容' });
    expect(plus.compareDocumentPosition(field()) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(
      field().compareDocumentPosition(within(line).getByRole('button', { name: '停止' })) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    const model = screen.getByRole('button', { name: /Opus 5\.5/ });
    const mode = screen.getByRole('button', { name: '手動核准' });
    const usage = screen.getByRole('button', { name: /^用量/ });
    for (const control of [model, mode, usage]) expect(line).not.toContainElement(control);
    // Model, then mode, then usage at the far end.
    expect(model.compareDocumentPosition(mode) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(mode.compareDocumentPosition(usage) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('counts a message handed over whose turn has not started yet as busy', async () => {
    act(() => chat.awaitTurn());
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    expect(screen.getByRole('button', { name: '停止' })).toBeInTheDocument();
    await queue('right after');
    expect(waiting().map((entry) => entry.text)).toEqual(['right after']);
  });

  /** What Stop says of itself. */
  async function stopTooltip(user: { tab: () => Promise<void> }): Promise<HTMLElement> {
    // Stop comes back once the moment after a send has passed.
    const stop = await screen.findByRole('button', { name: '停止' }, { timeout: 2000 });
    // Keyboard focus shows a tooltip at once.
    await user.tab();
    act(() => stop.focus());
    const tooltip = await screen.findByRole('tooltip');
    expect(tooltip).toHaveTextContent('停止');
    return tooltip;
  }

  it('says what Stop does to the waiting messages', async () => {
    const { user } = await busyComposer();
    await queue('later');
    await screen.findByRole('region', { name: '等待中的訊息' });
    expect(await stopTooltip(user)).toHaveTextContent('等待中的訊息會接著送出');
  });

  it.each([
    ['its turn has not begun: they come back to the box', { isRunning: false, awaitingTurn: true }],
    ['a used-up limit keeps them', { waiting: [{ ...LATER, state: 'failed' as const }] }],
  ])('does not say that they go on when %s', async (_when, patch) => {
    const { user } = await busyComposer();
    act(() => patchChat(TAB, { waiting: [LATER], ...patch }));
    await screen.findByRole('region', { name: '等待中的訊息' });
    expect(await stopTooltip(user)).not.toHaveTextContent('接著送出');
  });

  it('queues on Enter, empties the box, and says so', async () => {
    await busyComposer();
    await queue(' fix the README too ');
    const region = await screen.findByRole('region', { name: '等待中的訊息' });
    expect(within(region).getByText('fix the README too')).toBeInTheDocument();
    expect(field()).toHaveValue('');
    expect(sends()).toEqual([
      { kind: 'send', text: 'fix the README too', images: [], when: 'queue' },
    ]);
    expect(mocks.stopTurn).not.toHaveBeenCalled();
    expect(mocks.announce).toHaveBeenCalledWith('已排入等待，共 1 則');
    expect(field()).toHaveFocus();
  });

  it('sends now on ⌘↩ or Ctrl+Enter: the daemon stops the turn and sends the list', async () => {
    await busyComposer();
    fireEvent.change(field(), { target: { value: 'now please' } });
    fireEvent.keyDown(field(), { key: 'Enter', metaKey: true });
    await waitFor(() => expect(sends()).toMatchObject([{ text: 'now please', when: 'now' }]));
    expect(waiting().map((entry) => entry.text)).toEqual(['now please']);
    expect(field()).toHaveValue('');

    // With nothing typed it still sends what waits.
    fireEvent.keyDown(field(), { key: 'Enter', ctrlKey: true });
    await waitFor(() => expect(chat.sent('stop')).toHaveLength(1));
    expect(waiting()).toHaveLength(1);
  });

  it('sends now from the list, taking what is typed along', async () => {
    const { user } = await busyComposer();
    await queue('first');
    await screen.findByRole('region', { name: '等待中的訊息' });
    fireEvent.change(field(), { target: { value: 'second' } });
    await user.click(within(list()).getByRole('button', { name: '立即送出' }));
    await waitFor(() => expect(waiting().map((entry) => entry.text)).toEqual(['first', 'second']));
    expect(sends().at(-1)).toMatchObject({ text: 'second', when: 'now' });
  });

  it('takes the whole list back on ↑, and only when the box is empty', async () => {
    await busyComposer();
    await queue('first');
    await queue('second');
    await waitFor(() => expect(waiting()).toHaveLength(2));
    fireEvent.change(field(), { target: { value: 'x' } });
    fireEvent.keyDown(field(), { key: 'ArrowUp' });
    expect(waiting()).toHaveLength(2);
    expect(field()).toHaveValue('x');

    fireEvent.change(field(), { target: { value: '' } });
    fireEvent.keyDown(field(), { key: 'ArrowUp', altKey: true });
    expect(waiting()).toHaveLength(2);
    fireEvent.keyDown(field(), { key: 'ArrowUp' });
    expect(waiting()).toHaveLength(0);
    await waitFor(() => expect(field()).toHaveValue('first\nsecond'));
    expect(screen.queryByRole('region', { name: '等待中的訊息' })).toBeNull();
    expect(mocks.announce).toHaveBeenLastCalledWith('已收回到輸入框');
    expect(field()).toHaveFocus();
  });

  it('takes one entry back ahead of what is typed, and puts the caret after it', async () => {
    const { user } = await busyComposer();
    await queue('fix typo');
    await screen.findByRole('region', { name: '等待中的訊息' });
    fireEvent.change(field(), { target: { value: 'and more' } });
    await user.click(within(list()).getByRole('button', { name: '收回' }));
    await waitFor(() => expect(field()).toHaveValue('fix typo\nand more'));
    expect(field()).toHaveFocus();
    expect((field() as HTMLTextAreaElement).selectionStart).toBe('fix typo'.length);
    expect(mocks.announce).toHaveBeenLastCalledWith('已收回到輸入框');
  });

  it('keeps an entry whose photos no longer fit in the box, and says why', async () => {
    const { user } = await busyComposer();
    fireEvent.paste(field(), { clipboardData: { files: [image()] } });
    await screen.findByRole('img', { name: PHOTO });
    await queue('with a photo');
    await screen.findByRole('region', { name: '等待中的訊息' });
    fireEvent.paste(field(), {
      clipboardData: { files: [image(), image(), image(), image(), image()] },
    });
    await waitFor(() => expect(screen.getAllByRole('img', { name: PHOTO })).toHaveLength(5));
    await user.click(within(list()).getByRole('button', { name: '收回' }));
    expect(waiting()).toHaveLength(1);
    expect(await screen.findByText('輸入框放不下這些相片，先移除一些再收回')).toBeInTheDocument();
  });

  it('stops taking messages at twenty', async () => {
    await busyComposer();
    act(() =>
      chat.setQueue(
        Array.from({ length: 20 }, (_, index) => ({
          id: `w${index}`,
          key: `send-${index}`,
          text: `message ${index}`,
          images: [],
          isFailed: false,
        })),
      ),
    );
    fireEvent.change(field(), { target: { value: 'one more' } });
    expect(screen.getByRole('button', { name: '排入等待' })).toBeDisabled();
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(await screen.findByText('等待中的訊息最多 20 則')).toBeInTheDocument();
    expect(waiting()).toHaveLength(20);
    expect(field()).toHaveValue('one more');
    // A command waits with them; one the view answers itself has nothing to wait for.
    fireEvent.change(field(), { target: { value: '/compact' } });
    expect(screen.getByRole('button', { name: '排入等待' })).toBeDisabled();
    fireEvent.change(field(), { target: { value: '/usage' } });
    expect(screen.getByRole('button', { name: '排入等待' })).toBeEnabled();
  });
});

describe('Composer, where the conversation may start in a worktree', () => {
  const LAUNCH: WorktreeLaunch = {
    name: 'fix-login',
    base: 'fresh',
    setsBase: false,
    isExisting: false,
  };

  beforeEach(freshChat);

  const field = () => screen.getByRole('textbox', { hidden: true });

  async function typed(text: string) {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: text } });
  }

  it('sends nothing over a name that cannot be used, and sends the person to the name', async () => {
    mocks.worktreeToStart.mockResolvedValueOnce({ problem: 'invalid' });
    await typed('hello');
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(mocks.focusWorktreeName).toHaveBeenCalledWith(TAB));
    expect(mocks.worktreeToStart).toHaveBeenCalledWith(TAB);
    expect(sends()).toEqual([]);
    expect(mocks.launchInWorktree).not.toHaveBeenCalled();
    expect(field()).toHaveValue('hello');
    // The next try is a send like any other.
    expect(screen.getByRole('button', { name: '傳送' })).toBeEnabled();
  });

  it('moves the message to a tab that starts in the worktree, and empties the box', async () => {
    mocks.worktreeToStart.mockResolvedValueOnce({ launch: LAUNCH });
    await typed('  fix the login timeout ');
    fireEvent.paste(field(), { clipboardData: { files: [image()] } });
    await screen.findByRole('img', { name: PHOTO });

    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(mocks.launchInWorktree).toHaveBeenCalledWith(TAB, LAUNCH, {
        text: '  fix the login timeout ',
        // The pasted photo, read into memory.
        images: [expect.any(Blob)],
        files: [],
      }),
    );
    expect(sends()).toEqual([]);
    await waitFor(() => expect(field()).toHaveValue(''));
    expect(screen.queryByRole('img', { name: PHOTO })).toBeNull();
    // The images went along as files: their previews here are let go.
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:preview');
  });

  it('keeps the message when the new tab could not be opened', async () => {
    mocks.worktreeToStart.mockResolvedValueOnce({ launch: LAUNCH });
    mocks.launchInWorktree.mockReturnValueOnce(false);
    await typed('hello');
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(mocks.launchInWorktree).toHaveBeenCalled());
    expect(field()).toHaveValue('hello');
    expect(field()).toHaveFocus();
  });

  it('answers a command it can show itself before anything starts', async () => {
    await typed('/usage');
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(await screen.findByRole('dialog')).toHaveTextContent('用量');
    expect(mocks.worktreeToStart).not.toHaveBeenCalled();
  });
});

describe('Composer.sendDraft', () => {
  beforeEach(freshChat);

  const field = () => screen.getByRole('textbox', { hidden: true });

  async function composer() {
    const ref = createRef<ComposerHandle>();
    renderWithProviders(<Composer tabId={TAB} ref={ref} />);
    await screen.findByRole('textbox');
    if (!ref.current) throw new Error('no handle');
    return ref.current;
  }

  /** A prompt that shows when the test says so. */
  function promptLater() {
    let show: (isShown: boolean) => void = () => {};
    mocks.waitForPrompt.mockImplementationOnce(
      (_tabId: string) =>
        new Promise<boolean>((resolve) => {
          show = resolve;
        }),
    );
    return (isShown: boolean) => act(() => show(isShown));
  }

  it('shows the draft, unchangeable, until the prompt can take it, then sends it', async () => {
    const show = promptLater();
    const handle = await composer();
    let sent: Promise<void> = Promise.resolve();
    act(() => {
      sent = handle.sendDraft({ text: ' fix the login timeout ', images: [], files: [] });
    });
    await waitFor(() => expect(field()).toHaveValue(' fix the login timeout '));
    expect(field()).toHaveAttribute('readonly');
    expect(field().closest('[data-field-row]')).toHaveAttribute('data-held');
    expect(screen.getByRole('button', { name: '傳送' })).toBeDisabled();
    // Enter does nothing while it waits.
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(sends()).toEqual([]);

    await show(true);
    await act(() => sent);
    expect(mocks.waitForPrompt).toHaveBeenCalledWith(TAB);
    expect(sends()).toEqual([
      { kind: 'send', text: 'fix the login timeout', images: [], when: 'queue' },
    ]);
    expect(field()).toHaveValue('');
    expect(field()).not.toHaveAttribute('readonly');
  });

  it('sends the images along', async () => {
    const handle = await composer();
    await act(() => handle.sendDraft({ text: '', images: [image()], files: [] }));
    expect(sends()).toMatchObject([{ images: ['img-1'] }]);
    expect(screen.queryByRole('img', { name: PHOTO })).toBeNull();
  });

  it('leaves the draft in the box, unsent and editable, when the prompt never shows', async () => {
    const show = promptLater();
    const handle = await composer();
    let sent: Promise<void> = Promise.resolve();
    act(() => {
      sent = handle.sendDraft({ text: 'hello', images: [], files: [] });
    });
    await show(false);
    await act(() => sent);
    expect(sends()).toEqual([]);
    expect(field()).toHaveValue('hello');
    expect(field()).not.toHaveAttribute('readonly');
    expect(screen.getByRole('button', { name: '傳送' })).toBeEnabled();
  });

  it('leaves the draft in the box when sending fails', async () => {
    chat.failImages();
    const handle = await composer();
    await act(() => handle.sendDraft({ text: 'hello', images: [image()], files: [] }));
    expect(chat.fake.sent('chat.addImage')).toHaveLength(1);
    expect(sends()).toEqual([]);
    expect(field()).toHaveValue('hello');
    expect(screen.getByRole('img', { name: PHOTO })).toBeInTheDocument();
  });

  it('waits for nothing when there is nothing to send', async () => {
    const handle = await composer();
    await act(() => handle.sendDraft({ text: '  ', images: [], files: [] }));
    expect(mocks.waitForPrompt).not.toHaveBeenCalled();
    expect(field()).toHaveValue('');
  });
});
