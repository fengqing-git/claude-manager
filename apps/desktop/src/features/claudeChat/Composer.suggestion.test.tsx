import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { Composer } from './Composer';
import { useChatStore } from './chatStore';
import { forgetDraft, readDraft } from './draft/draftStore';
import type { ChatEvent } from './protocol';

const mocks = vi.hoisted(() => ({
  fillPrompt: vi.fn(async (..._args: unknown[]) => 'filled' as const),
  inputTerminal: vi.fn(),
  announce: vi.fn(),
  switchMode: vi.fn(async () => 'switched'),
}));

vi.mock('@/ui/LiveRegion', () => ({ announce: mocks.announce }));
vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  inputTerminal: mocks.inputTerminal,
  readTerminalTail: vi.fn(() => ''),
}));
vi.mock('./bridgeSession', () => ({
  fillPrompt: mocks.fillPrompt,
  uploadImage: vi.fn(async () => '/cache/x.png'),
  noteHandover: vi.fn(),
  stopTurn: vi.fn(),
  chooseModel: vi.fn(),
  refreshUsage: vi.fn(),
  showChatPane: vi.fn(),
  refreshContext: vi.fn(),
  refreshMcp: vi.fn(),
  reconnectMcp: vi.fn(),
}));
vi.mock('./worktree/worktreeLaunch', async (original) => ({
  ...(await original<typeof import('./worktree/worktreeLaunch')>()),
  worktreeToStart: vi.fn(async () => null),
}));
vi.mock('./modeControl', () => ({ switchMode: mocks.switchMode, syncMode: vi.fn() }));

const TAB = 'tab';
const NEXT = 'run the tests you just wrote';

const field = () => screen.getByRole('textbox');
const ghost = () => screen.queryByText(NEXT, { selector: 'span' });
const offered = () => useChatStore.getState().chats[TAB]?.suggestion ?? null;
const receive = (event: ChatEvent) =>
  act(() => useChatStore.getState().receive(TAB, { type: 'event', event }));

async function mount() {
  renderWithProviders(<Composer tabId={TAB} />);
  await screen.findByRole('textbox');
  await receive({ kind: 'suggestion', text: NEXT });
}

describe('Composer suggestion', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useChatStore.getState().begin(TAB);
    useChatStore.getState().activate(TAB, '2.1.325', 'claude-opus-5-5', 'high');
    forgetDraft(TAB);
  });

  it('shows the suggestion dim in the empty box, with its key and a hint for screen readers', async () => {
    await mount();
    expect(ghost()).toBeInTheDocument();
    expect(ghost()?.closest('[aria-hidden="true"]')).not.toBeNull();
    expect(screen.getByText('Tab')).toBeInTheDocument();
    expect(field()).not.toHaveAttribute('placeholder');
    expect(field()).toHaveAccessibleDescription(new RegExp(`${NEXT}.*Tab`));
  });

  it('puts the suggestion in the box on Tab, the caret after it, without sending', async () => {
    await mount();
    fireEvent.keyDown(field(), { key: 'Tab' });
    expect(field()).toHaveValue(NEXT);
    expect(readDraft(TAB).text).toBe(NEXT);
    expect(ghost()).toBeNull();
    expect(offered()).toBeNull();
    expect(mocks.announce).toHaveBeenCalledWith('已把建議放進輸入框');
    await waitFor(() => expect((field() as HTMLTextAreaElement).selectionStart).toBe(NEXT.length));
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
  });

  it('takes the suggestion on → as the terminal does', async () => {
    await mount();
    fireEvent.keyDown(field(), { key: 'ArrowRight' });
    expect(field()).toHaveValue(NEXT);
  });

  it('sends the suggestion on Enter, typed into the CLI’s box like any message', async () => {
    await mount();
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(mocks.fillPrompt).toHaveBeenCalledWith(TAB, `${NEXT} `, 'replace'));
    await waitFor(() => expect(mocks.inputTerminal).toHaveBeenLastCalledWith(TAB, '\r'));
    await waitFor(() => expect(field()).toHaveValue(''));
    expect(ghost()).toBeNull();
  });

  it('puts a suggestion the box cut off in the box on Enter instead of sending it unseen', async () => {
    await mount();
    const line = ghost() as HTMLElement;
    Object.defineProperty(line, 'scrollWidth', { value: 900 });
    Object.defineProperty(line, 'clientWidth', { value: 300 });
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(field()).toHaveValue(NEXT);
    expect(ghost()).toBeNull();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
  });

  it('lets Esc dismiss it, and keeps the chat’s own Esc from acting on that press', async () => {
    await mount();
    const seen = vi.fn();
    window.addEventListener('keydown', seen);
    fireEvent.keyDown(field(), { key: 'Escape' });
    window.removeEventListener('keydown', seen);
    expect(seen.mock.calls[0]?.[0].defaultPrevented).toBe(true);
    expect(ghost()).toBeNull();
    expect(offered()).toBeNull();
    expect(field()).toHaveAttribute('placeholder', '想做什麼都可以');
  });

  it('goes the moment anything is typed, and stays gone when the box is emptied again', async () => {
    await mount();
    fireEvent.change(field(), { target: { value: 'f' } });
    expect(ghost()).toBeNull();
    fireEvent.change(field(), { target: { value: '' } });
    expect(ghost()).toBeNull();
    expect(offered()).toBeNull();
  });

  it('goes when an input method starts composing, and its keys stay the input method’s', async () => {
    await mount();
    fireEvent.keyDown(field(), { key: 'Tab', keyCode: 229 });
    fireEvent.keyDown(field(), { key: 'Enter', isComposing: true });
    expect(field()).toHaveValue('');
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
    expect(ghost()).toBeInTheDocument();
    fireEvent.compositionStart(field());
    expect(ghost()).toBeNull();
    expect(offered()).toBeNull();
  });

  it('leaves Tab, Shift+Tab and Enter as they were when nothing is suggested', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    const tab = fireEvent.keyDown(field(), { key: 'Tab' });
    expect(tab).toBe(true);
    fireEvent.keyDown(field(), { key: 'Tab', shiftKey: true });
    expect(mocks.switchMode).toHaveBeenCalled();
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
  });

  it('keeps Shift+Tab switching the mode while a suggestion shows', async () => {
    await mount();
    fireEvent.keyDown(field(), { key: 'Tab', shiftKey: true });
    expect(mocks.switchMode).toHaveBeenCalled();
    expect(field()).toHaveValue('');
    expect(ghost()).toBeInTheDocument();
  });

  it('is not shown over a draft or attached photos, and comes back when they go', async () => {
    renderWithProviders(<Composer tabId={TAB} />);
    await screen.findByRole('textbox');
    fireEvent.change(field(), { target: { value: 'my own words' } });
    await receive({ kind: 'suggestion', text: NEXT });
    expect(ghost()).toBeNull();
    expect(offered()).toBe(NEXT);
    // Cleared in one go (select all, delete): the box is empty again and offers it.
    fireEvent.change(field(), { target: { value: '' } });
    expect(ghost()).toBeInTheDocument();
  });

  it('goes as the next turn starts, and is not shown while one runs', async () => {
    await mount();
    await receive({ kind: 'turn_start', turn: 't2' });
    expect(ghost()).toBeNull();
    await receive({ kind: 'suggestion', text: NEXT });
    expect(ghost()).toBeNull();
    expect(offered()).toBeNull();
  });
});
