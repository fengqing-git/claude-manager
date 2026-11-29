import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { createRef } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { Composer, type ComposerHandle } from './Composer';
import type { QueuedPrompt } from './chatModel';
import { useChatStore } from './chatStore';
import { forgetDraft, readDraft } from './draft/draftStore';
import type { WorktreeLaunch } from './worktree/worktreeModel';

const mocks = vi.hoisted(() => ({
  fillPrompt: vi.fn(async (..._args: unknown[]) => 'filled' as const),
  uploadImage: vi.fn(async (..._args: unknown[]): Promise<string | null> => '/cache/x.png'),
  inputTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => '> [Image #1]'),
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
  inputTerminal: mocks.inputTerminal,
  readTerminalTail: mocks.readTerminalTail,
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
vi.mock('./bridgeSession', () => ({
  fillPrompt: mocks.fillPrompt,
  uploadImage: mocks.uploadImage,
  noteHandover: vi.fn(),
  stopTurn: mocks.stopTurn,
  chooseModel: vi.fn(),
  refreshUsage: vi.fn(),
  showChatPane: mocks.showChatPane,
  refreshContext: vi.fn(),
  refreshMcp: vi.fn(),
  reconnectMcp: vi.fn(),
}));
vi.mock('./modeControl', () => ({ switchMode: vi.fn(), syncMode: vi.fn() }));

const TAB = 'tab';
const image = () => new File(['x'], 'x.png', { type: 'image/png' });

function freshChat() {
  vi.clearAllMocks();
  toastQueue.clear();
  URL.createObjectURL = vi.fn(() => 'blob:preview');
  URL.revokeObjectURL = vi.fn();
  useChatStore.getState().begin(TAB);
  useChatStore.getState().activate(TAB, '2.1.325', 'claude-opus-5-5', 'high');
  forgetDraft(TAB);
}

const startTurn = () =>
  act(() =>
    useChatStore.getState().receive(TAB, {
      type: 'event',
      event: { kind: 'turn_start', turn: 't' },
    }),
  );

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
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
  });

  it('sends on Enter and clears, and keeps a new line on Shift+Enter', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: ' hello ' } });
    fireEvent.keyDown(field(), { key: 'Enter', shiftKey: true });
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(mocks.fillPrompt).toHaveBeenCalledWith(TAB, 'hello ', 'replace'));
    await waitFor(() => expect(field()).toHaveValue(''));
    await waitFor(() => expect(mocks.inputTerminal).toHaveBeenLastCalledWith(TAB, '\r'));
    // Whatever kept the last worktree from being made is said and done with.
    await waitFor(() => expect(mocks.dismissLaunchError).toHaveBeenCalledWith(TAB));
  });

  it('sends on ⌘↩ just as on Enter while Claude is idle', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: 'hello' } });
    fireEvent.keyDown(field(), { key: 'Enter', metaKey: true });
    await waitFor(() => expect(mocks.fillPrompt).toHaveBeenCalledWith(TAB, 'hello ', 'replace'));
    expect(mocks.stopTurn).not.toHaveBeenCalled();
  });

  it('keeps the message when sending fails', async () => {
    mocks.uploadImage.mockResolvedValueOnce(null);
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: 'keep me' } });
    fireEvent.paste(field(), { clipboardData: { files: [image()] } });
    await screen.findByRole('img');
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(mocks.uploadImage).toHaveBeenCalled());
    await waitFor(() => expect(field()).toHaveValue('keep me'));
    expect(screen.getByRole('img')).toBeInTheDocument();
  });

  it('leaves Esc to the chat panel, which knows what else is open', async () => {
    startTurn();
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.keyDown(field(), { key: 'Escape' });
    expect(mocks.stopTurn).not.toHaveBeenCalled();
  });

  it('takes pasted images, sends them, and lets one go before sending', async () => {
    const { user } = renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.paste(field(), { clipboardData: { files: [image()] } });
    expect(await screen.findByRole('img')).toHaveAttribute('src', 'blob:preview');
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(mocks.uploadImage).toHaveBeenCalledWith(TAB, expect.any(String), 'png', 'eA=='),
    );
    await waitFor(() => expect(mocks.inputTerminal).toHaveBeenLastCalledWith(TAB, '\r'));
    expect(screen.queryByRole('img')).toBeNull();
    // Sent images keep their previews: the conversation shows them.
    expect(URL.revokeObjectURL).not.toHaveBeenCalled();

    fireEvent.paste(field(), { clipboardData: { files: [image()] } });
    await screen.findByRole('img');
    await user.click(screen.getByRole('button', { name: '移除相片' }));
    expect(screen.queryByRole('img')).toBeNull();
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:preview');
  });

  it('leaves pasted words to the field', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.paste(field(), { clipboardData: { files: [] } });
    expect(screen.queryByRole('img')).toBeNull();
  });

  it.each(['/context', '/usage'])('answers %s with the usage panel', async (command) => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: command } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(await screen.findByRole('dialog')).toHaveTextContent('用量');
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
    expect(mocks.inputTerminal).not.toHaveBeenCalled();
    expect(screen.getByRole('textbox', { hidden: true })).toHaveValue('');
  });

  it('runs the effect around the box when Ultracode turns on', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    const box = (await screen.findByRole('textbox')).closest('[data-field-row]') as HTMLElement;
    expect(box).not.toHaveAttribute('data-flash');
    act(() => useChatStore.getState().setUltracode(TAB, true));
    expect(box).toHaveAttribute('data-flash');
  });

  it('offers slash commands and completes the highlighted one', async () => {
    useChatStore.getState().receive(TAB, {
      type: 'event',
      event: {
        kind: 'commands',
        list: [
          { name: 'compact', description: 'Compact' },
          { name: 'context', description: 'Context' },
        ],
      },
    });
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: '/con' } });
    expect(screen.getByText('/context')).toBeInTheDocument();
    expect(screen.queryByText('/compact')).toBeNull();
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(field()).toHaveValue('/context ');
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
  });
});

describe('Composer, the draft', () => {
  beforeEach(freshChat);

  it('is still there, caret at its end, after the view is gone and back', async () => {
    const first = renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'half a thought' } });
    fireEvent.paste(screen.getByRole('textbox'), { clipboardData: { files: [image()] } });
    await screen.findByRole('img');
    first.unmount();
    // Leaving the view lets nothing go: the tab still holds the photo.
    expect(URL.revokeObjectURL).not.toHaveBeenCalled();

    renderWithProviders(<Composer tabId={TAB} />);
    const box = await screen.findByRole('textbox');
    expect(box).toHaveValue('half a thought');
    expect(box).toHaveFocus();
    expect((box as HTMLTextAreaElement).selectionStart).toBe('half a thought'.length);
    expect(screen.getByRole('img')).toHaveAttribute('src', 'blob:preview');
  });

  it('belongs to its own tab', async () => {
    useChatStore.getState().begin('other');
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

    act(() =>
      useChatStore.getState().receive(TAB, {
        type: 'event',
        event: { kind: 'turn_end', turn: 't', reason: 'done', detail: '' },
      }),
    );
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
    act(() => useChatStore.getState().setAwaitingTurn(TAB, true));
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    expect(screen.getByRole('button', { name: '停止' })).toBeInTheDocument();
    await queue('right after');
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
  });

  it('says what Stop does to the waiting messages', async () => {
    const { user } = await busyComposer();
    await queue('later');
    await screen.findByRole('region', { name: '等待中的訊息' });
    // Stop comes back once the moment after the send has passed.
    const stop = await screen.findByRole('button', { name: '停止' }, { timeout: 2000 });
    // Keyboard focus shows a tooltip at once.
    await user.tab();
    act(() => stop.focus());
    const tooltip = await screen.findByRole('tooltip');
    expect(tooltip).toHaveTextContent('停止');
    expect(tooltip).toHaveTextContent('等待中的訊息會接著送出');
  });

  it('queues on Enter, empties the box, and says so', async () => {
    await busyComposer();
    await queue(' fix the README too ');
    const region = await screen.findByRole('region', { name: '等待中的訊息' });
    expect(within(region).getByText('fix the README too')).toBeInTheDocument();
    expect(field()).toHaveValue('');
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
    expect(mocks.stopTurn).not.toHaveBeenCalled();
    expect(mocks.announce).toHaveBeenCalledWith('已排入等待，共 1 則');
    expect(field()).toHaveFocus();
  });

  it('sends now on ⌘↩ or Ctrl+Enter: the draft joins the list and the turn stops', async () => {
    await busyComposer();
    fireEvent.change(field(), { target: { value: 'now please' } });
    fireEvent.keyDown(field(), { key: 'Enter', metaKey: true });
    await waitFor(() => expect(mocks.stopTurn).toHaveBeenCalledWith(TAB));
    expect(waiting().map((entry) => entry.text)).toEqual(['now please']);
    expect(field()).toHaveValue('');

    // With nothing typed it still sends what waits.
    mocks.stopTurn.mockClear();
    fireEvent.keyDown(field(), { key: 'Enter', ctrlKey: true });
    expect(mocks.stopTurn).toHaveBeenCalledWith(TAB);
    expect(waiting()).toHaveLength(1);
  });

  it('sends now from the list, taking what is typed along', async () => {
    const { user } = await busyComposer();
    await queue('first');
    await screen.findByRole('region', { name: '等待中的訊息' });
    fireEvent.change(field(), { target: { value: 'second' } });
    await user.click(within(list()).getByRole('button', { name: '立即送出' }));
    await waitFor(() => expect(mocks.stopTurn).toHaveBeenCalledWith(TAB));
    expect(waiting().map((entry) => entry.text)).toEqual(['first', 'second']);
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
    expect(field()).toHaveValue('first\nsecond');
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
    expect(field()).toHaveValue('fix typo\nand more');
    expect(field()).toHaveFocus();
    expect((field() as HTMLTextAreaElement).selectionStart).toBe('fix typo'.length);
    expect(mocks.announce).toHaveBeenLastCalledWith('已收回到輸入框');
  });

  it('keeps an entry whose photos no longer fit in the box, and says why', async () => {
    const { user } = await busyComposer();
    fireEvent.paste(field(), { clipboardData: { files: [image()] } });
    await screen.findByRole('img');
    await queue('with a photo');
    await screen.findByRole('region', { name: '等待中的訊息' });
    fireEvent.paste(field(), {
      clipboardData: { files: [image(), image(), image(), image(), image()] },
    });
    await waitFor(() => expect(screen.getAllByRole('img')).toHaveLength(5));
    await user.click(within(list()).getByRole('button', { name: '收回' }));
    expect(waiting()).toHaveLength(1);
    expect(await screen.findByText('輸入框放不下這些相片，先移除一些再收回')).toBeInTheDocument();
  });

  it('stops taking messages at twenty', async () => {
    await busyComposer();
    act(() =>
      useChatStore.getState().updateWaiting(TAB, () =>
        Array.from({ length: 20 }, (_, index) => ({
          id: `w${index}`,
          text: `message ${index}`,
          images: [],
          state: 'waiting' as const,
        })),
      ),
    );
    fireEvent.change(field(), { target: { value: 'one more' } });
    expect(screen.getByRole('button', { name: '排入等待' })).toBeDisabled();
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(await screen.findByText('等待中的訊息最多 20 則')).toBeInTheDocument();
    expect(waiting()).toHaveLength(20);
    expect(field()).toHaveValue('one more');
  });

  it('never holds a slash command', async () => {
    await busyComposer();
    fireEvent.change(field(), { target: { value: '/compact' } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(mocks.inputTerminal).toHaveBeenLastCalledWith(TAB, '\r'));
    expect(waiting()).toHaveLength(0);
    expect(screen.queryByRole('region', { name: '等待中的訊息' })).toBeNull();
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
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
    expect(mocks.launchInWorktree).not.toHaveBeenCalled();
    expect(field()).toHaveValue('hello');
    // The next try is a send like any other.
    expect(screen.getByRole('button', { name: '傳送' })).toBeEnabled();
  });

  it('moves the message to a tab that starts in the worktree, and empties the box', async () => {
    mocks.worktreeToStart.mockResolvedValueOnce({ launch: LAUNCH });
    await typed('  fix the login timeout ');
    const photo = image();
    fireEvent.paste(field(), { clipboardData: { files: [photo] } });
    await screen.findByRole('img');

    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(mocks.launchInWorktree).toHaveBeenCalledWith(TAB, LAUNCH, {
        text: '  fix the login timeout ',
        images: [photo],
      }),
    );
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
    await waitFor(() => expect(field()).toHaveValue(''));
    expect(screen.queryByRole('img')).toBeNull();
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
      sent = handle.sendDraft({ text: ' fix the login timeout ', images: [] });
    });
    await waitFor(() => expect(field()).toHaveValue(' fix the login timeout '));
    expect(field()).toHaveAttribute('readonly');
    expect(field().closest('[data-field-row]')).toHaveAttribute('data-held');
    expect(screen.getByRole('button', { name: '傳送' })).toBeDisabled();
    // Enter does nothing while it waits.
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(mocks.fillPrompt).not.toHaveBeenCalled();

    await show(true);
    await act(() => sent);
    expect(mocks.waitForPrompt).toHaveBeenCalledWith(TAB);
    expect(mocks.fillPrompt).toHaveBeenCalledWith(TAB, 'fix the login timeout ', 'replace');
    expect(mocks.inputTerminal).toHaveBeenLastCalledWith(TAB, '\r');
    expect(field()).toHaveValue('');
    expect(field()).not.toHaveAttribute('readonly');
  });

  it('sends the images along', async () => {
    const handle = await composer();
    await act(() => handle.sendDraft({ text: '', images: [image()] }));
    expect(mocks.uploadImage).toHaveBeenCalledWith(TAB, expect.any(String), 'png', 'eA==');
    expect(screen.queryByRole('img')).toBeNull();
  });

  it('leaves the draft in the box, unsent and editable, when the prompt never shows', async () => {
    const show = promptLater();
    const handle = await composer();
    let sent: Promise<void> = Promise.resolve();
    act(() => {
      sent = handle.sendDraft({ text: 'hello', images: [] });
    });
    await show(false);
    await act(() => sent);
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
    expect(field()).toHaveValue('hello');
    expect(field()).not.toHaveAttribute('readonly');
    expect(screen.getByRole('button', { name: '傳送' })).toBeEnabled();
  });

  it('leaves the draft in the box when sending fails', async () => {
    mocks.uploadImage.mockResolvedValueOnce(null);
    const handle = await composer();
    await act(() => handle.sendDraft({ text: 'hello', images: [image()] }));
    expect(mocks.uploadImage).toHaveBeenCalled();
    expect(field()).toHaveValue('hello');
    expect(screen.getByRole('img')).toBeInTheDocument();
  });

  it('waits for nothing when there is nothing to send', async () => {
    const handle = await composer();
    await act(() => handle.sendDraft({ text: '  ', images: [] }));
    expect(mocks.waitForPrompt).not.toHaveBeenCalled();
    expect(field()).toHaveValue('');
  });
});
