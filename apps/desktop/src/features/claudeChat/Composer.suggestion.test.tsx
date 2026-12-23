import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { Composer } from './Composer';
import { useChatStore } from './chatStore';
import { actAsViewer, patchChat, setRunning, showChat } from './chatTestKit';
import { forgetDraft, readDraft } from './draft/draftStore';

const mocks = vi.hoisted(() => ({
  tryCommand: vi.fn(async (..._args: unknown[]) => ({ result: { outcome: 'sent' } })),
  announce: vi.fn(),
  switchMode: vi.fn(async () => 'switched'),
}));

vi.mock('@/ui/LiveRegion', () => ({ announce: mocks.announce }));
vi.mock('./viewer/daemonCommands', async (original) => ({
  ...(await original<typeof import('./viewer/daemonCommands')>()),
  tryCommand: mocks.tryCommand,
}));
vi.mock('./chatActions', () => ({
  stopTurn: vi.fn(),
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
const suggest = () => act(() => patchChat(TAB, { suggestion: NEXT }));

async function mount() {
  renderWithProviders(<Composer tabId={TAB} />);
  await screen.findByRole('textbox');
  suggest();
}

describe('Composer suggestion', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    actAsViewer();
    showChat(TAB, { cli: '2.1.325', model: 'claude-opus-5-5', effort: 'high' });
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
    expect(mocks.tryCommand).not.toHaveBeenCalled();
  });

  it('takes the suggestion on → as the terminal does', async () => {
    await mount();
    fireEvent.keyDown(field(), { key: 'ArrowRight' });
    expect(field()).toHaveValue(NEXT);
  });

  it('sends the suggestion on Enter, typed into the CLI’s box like any message', async () => {
    await mount();
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(mocks.tryCommand).toHaveBeenCalledWith(
        TAB,
        'send',
        { kind: 'send', text: NEXT, images: [], when: 'queue' },
        expect.any(String),
      ),
    );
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
    expect(mocks.tryCommand).not.toHaveBeenCalled();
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
    expect(mocks.tryCommand).not.toHaveBeenCalled();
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
    expect(mocks.tryCommand).not.toHaveBeenCalled();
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
    suggest();
    expect(ghost()).toBeNull();
    expect(offered()).toBe(NEXT);
    // Cleared in one go (select all, delete): the box is empty again and offers it.
    fireEvent.change(field(), { target: { value: '' } });
    expect(ghost()).toBeInTheDocument();
  });

  it('is not shown while a turn runs', async () => {
    await mount();
    act(() => setRunning(TAB, true));
    expect(ghost()).toBeNull();
  });
});
