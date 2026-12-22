import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { useRef } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { Composer } from './Composer';
import { useChatStore } from './chatStore';
import { setRunning, showChat } from './chatTestKit';
import { forgetDraft } from './draft/draftStore';
import type { FileEntry, FileList } from './mention/fileList';
import { switchMode } from './modeControl';
import { useChatEscape } from './useChatEscape';

const mocks = vi.hoisted(() => ({
  listFiles: vi.fn(
    async (_tabId: string, _query: string): Promise<FileList | null> => ({
      entries: [],
      isPartial: false,
    }),
  ),
  tryCommand: vi.fn(async (..._args: unknown[]) => ({ result: { outcome: 'sent' } })),
  escapeChat: vi.fn(() => true),
  stopTurn: vi.fn(),
  announce: vi.fn(),
}));

vi.mock('@/ui/LiveRegion', () => ({ announce: mocks.announce }));
vi.mock('./viewer/daemonCommands', async (original) => ({
  ...(await original<typeof import('./viewer/daemonCommands')>()),
  tryCommand: mocks.tryCommand,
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
  stopTurn: mocks.stopTurn,
  escapeChat: mocks.escapeChat,
  refreshUsage: vi.fn(),
  refreshContext: vi.fn(),
  showChatPane: vi.fn(),
}));
vi.mock('./modeControl', () => ({ switchMode: vi.fn(), syncMode: vi.fn() }));

const TAB = 'tab';
const file = (path: string): FileEntry => ({ path, isDir: false });
const folder = (path: string): FileEntry => ({ path, isDir: true });
const ROWS = [file('src/auth.rs'), folder('src/auth/'), file('src/auth/token.rs')];

function answer(entries: readonly FileEntry[], isPartial = false) {
  mocks.listFiles.mockResolvedValue({ entries, isPartial });
}

/** The chat panel around the box, so that Esc goes where it goes in the app. */
function Panel() {
  const root = useRef<HTMLElement>(null);
  useChatEscape(TAB, root);
  return (
    <section ref={root} aria-label="chat">
      <Composer tabId={TAB} />
    </section>
  );
}

const field = () => screen.getByRole('textbox') as HTMLTextAreaElement;
const list = () => screen.queryByRole('listbox', { name: '檔案' });
const options = () => screen.getAllByRole('option');

async function typed(text: string) {
  fireEvent.change(field(), { target: { value: text } });
  await act(async () => {});
}

async function mount() {
  const rendered = renderWithProviders(<Panel />);
  await screen.findByRole('textbox');
  return rendered;
}

describe('Composer, mentioning files with @', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    toastQueue.clear();
    answer(ROWS);
    showChat(TAB, { cli: '2.1.325', model: 'claude-opus-5-5', effort: 'high' });
    useChatStore.getState().showPane(TAB, 'chat');
    forgetDraft(TAB);
  });

  it('opens only while the caret is in a mention, and asks for what follows the @', async () => {
    await mount();
    await typed('hello');
    await typed('write to me@example.com');
    await act(() => new Promise((resolve) => setTimeout(resolve, 150)));
    expect(list()).toBeNull();
    expect(mocks.listFiles).not.toHaveBeenCalled();

    await typed('look at @src/au');
    expect(await screen.findByRole('listbox', { name: '檔案' })).toBeInTheDocument();
    expect(mocks.listFiles).toHaveBeenLastCalledWith(TAB, 'src/au');
    expect(options().map((option) => option.textContent?.replaceAll('\u200e', ''))).toEqual([
      'auth.rs src',
      'auth/ src 資料夾',
      'token.rs src/auth',
    ]);

    // The caret leaves the mention: the list goes.
    field().setSelectionRange(2, 2);
    fireEvent.select(field());
    await waitFor(() => expect(list()).toBeNull());
  });

  it('does not open while a Chinese candidate is being composed', async () => {
    await mount();
    fireEvent.compositionStart(field());
    await typed('看 @src');
    await act(() => new Promise((resolve) => setTimeout(resolve, 50)));
    expect(list()).toBeNull();
    fireEvent.compositionEnd(field());
    expect(await screen.findByRole('listbox')).toBeInTheDocument();
  });

  it('opens on the full-width ＠ of a Chinese input method, the caret left in place', async () => {
    await mount();
    await typed('看 ＠src');
    expect(field()).toHaveValue('看 @src');
    expect(field().selectionStart).toBe('看 @src'.length);
    expect(await screen.findByRole('listbox')).toBeInTheDocument();
    expect(mocks.listFiles).toHaveBeenLastCalledWith(TAB, 'src');
    // Inside a word it is a character like any other.
    await typed('看＠src');
    expect(field()).toHaveValue('看＠src');
  });

  it('says it is still listing when the answer is slow', async () => {
    mocks.listFiles.mockImplementation(() => new Promise(() => {}));
    await mount();
    await typed('@');
    expect(await screen.findByText('正在列出檔案…')).toBeInTheDocument();
  });

  it('says when nothing matches, and Enter then sends as usual', async () => {
    answer([]);
    await mount();
    await typed('@zzz');
    expect(await screen.findByText('沒有符合的檔案')).toBeInTheDocument();
    expect(mocks.announce).toHaveBeenCalledWith('沒有符合的檔案');
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(field()).toHaveValue(''));
    expect(mocks.tryCommand).toHaveBeenCalledTimes(1);
  });

  it('says when the folder could not be listed', async () => {
    mocks.listFiles.mockResolvedValue(null);
    await mount();
    await typed('@src');
    expect(await screen.findByText('無法列出這個資料夾的檔案')).toBeInTheDocument();
  });

  it('says after the rows when the listing was cut', async () => {
    answer(ROWS, true);
    await mount();
    await typed('@src');
    await screen.findByRole('listbox');
    expect(options()).toHaveLength(3);
    expect(screen.getByText('檔案太多，只列出一部分')).toBeInTheDocument();
  });

  it('moves with ↑ and ↓, wrapping, and takes a file on Enter without sending', async () => {
    await mount();
    await typed('look at @au');
    await screen.findByRole('listbox');
    const selected = () =>
      options().findIndex((option) => option.getAttribute('aria-selected') === 'true');
    expect(selected()).toBe(0);
    fireEvent.keyDown(field(), { key: 'ArrowDown' });
    expect(selected()).toBe(1);
    fireEvent.keyDown(field(), { key: 'ArrowUp' });
    fireEvent.keyDown(field(), { key: 'ArrowUp' });
    expect(selected()).toBe(2);
    fireEvent.keyDown(field(), { key: 'ArrowDown' });
    expect(selected()).toBe(0);

    expect(fireEvent.keyDown(field(), { key: 'Enter' })).toBe(false);
    expect(field()).toHaveValue('look at @src/auth.rs ');
    expect(field().selectionStart).toBe('look at @src/auth.rs '.length);
    await waitFor(() => expect(list()).toBeNull());
    expect(mocks.tryCommand).not.toHaveBeenCalled();
  });

  it('takes the highlighted row on Tab, and a row on a click', async () => {
    const { user } = await mount();
    await typed('@to');
    await screen.findByRole('listbox');
    fireEvent.keyDown(field(), { key: 'Tab' });
    expect(field()).toHaveValue('@src/auth.rs ');

    await typed('@src/auth.rs and @tok');
    await screen.findByRole('listbox');
    await user.click(screen.getByRole('option', { name: /token\.rs/ }));
    expect(field()).toHaveValue('@src/auth.rs and @src/auth/token.rs ');
    expect(field()).toHaveFocus();
  });

  it('leaves Shift+Tab to the mode switch with the list open, as the CLI does', async () => {
    await mount();
    await typed('@to');
    await screen.findByRole('listbox');
    fireEvent.keyDown(field(), { key: 'Tab', shiftKey: true });
    expect(field()).toHaveValue('@to');
    expect(switchMode).toHaveBeenCalledWith(TAB, 'acceptEdits');
  });

  it('keeps the list open on a folder, listing what is in it', async () => {
    await mount();
    await typed('@au');
    await screen.findByRole('listbox');
    fireEvent.keyDown(field(), { key: 'ArrowDown' });
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(field()).toHaveValue('@src/auth/');
    await waitFor(() => expect(mocks.listFiles).toHaveBeenLastCalledWith(TAB, 'src/auth/'));
    expect(list()).toBeInTheDocument();
  });

  it('closes on Esc without stopping the turn, until the mention changes', async () => {
    act(() => setRunning(TAB, true));
    await mount();
    await typed('@src');
    await screen.findByRole('listbox');
    expect(fireEvent.keyDown(field(), { key: 'Escape' })).toBe(false);
    await waitFor(() => expect(list()).toBeNull());
    expect(mocks.escapeChat).not.toHaveBeenCalled();
    expect(mocks.stopTurn).not.toHaveBeenCalled();

    // Moving about inside the same mention leaves it closed; typing in it opens it again.
    fireEvent.select(field());
    await act(async () => {});
    expect(list()).toBeNull();
    await typed('@src/');
    expect(await screen.findByRole('listbox')).toBeInTheDocument();

    // With the list closed, Esc is the chat panel's again.
    fireEvent.keyDown(field(), { key: 'Escape' });
    await waitFor(() => expect(list()).toBeNull());
    fireEvent.keyDown(field(), { key: 'Escape' });
    expect(mocks.escapeChat).toHaveBeenCalledWith(TAB);
  });

  it('ties the box to the list for screen readers', async () => {
    await mount();
    await typed('@au');
    const listbox = await screen.findByRole('listbox', { name: '檔案' });
    expect(field()).toHaveAttribute('aria-controls', listbox.id);
    expect(field()).toHaveAttribute('aria-expanded', 'true');
    expect(field()).toHaveAttribute('aria-autocomplete', 'list');
    const [first, second] = options();
    expect(field()).toHaveAttribute('aria-activedescendant', first?.id);
    fireEvent.keyDown(field(), { key: 'ArrowDown' });
    expect(field()).toHaveAttribute('aria-activedescendant', second?.id);
    expect(second).toHaveAccessibleName(/資料夾/);
    expect(first).not.toHaveAccessibleName(/資料夾/);

    await typed('@au ');
    await waitFor(() => expect(list()).toBeNull());
    expect(field()).not.toHaveAttribute('aria-expanded');
    expect(field()).not.toHaveAttribute('aria-activedescendant');
    expect(field()).not.toHaveAttribute('aria-controls');
  });

  it('lets the + menu type an @ at the caret, after a space when needed', async () => {
    const { user } = await mount();
    await typed('hello');
    await user.click(screen.getByRole('button', { name: '新增內容' }));
    await user.click(await screen.findByRole('menuitem', { name: '提及檔案' }));
    await waitFor(() => expect(field()).toHaveValue('hello @'));
    // Once the menu is gone and has given the focus back to its button, the box takes it.
    await waitFor(() => expect(field()).toHaveFocus());
    expect(field().selectionStart).toBe('hello @'.length);
    const listbox = await screen.findByRole('listbox');
    expect(within(listbox).getAllByRole('option')).toHaveLength(3);
    expect(mocks.listFiles).toHaveBeenLastCalledWith(TAB, '');
  });

  it('stays a list of files alone, with no headings, and the + menu keeps all three', async () => {
    const { user } = await mount();
    await typed('@');
    const listbox = await screen.findByRole('listbox', { name: '檔案' });
    expect(within(listbox).queryAllByRole('group')).toHaveLength(0);
    expect(within(listbox).getAllByRole('option')).toHaveLength(3);
    await user.click(screen.getByRole('button', { name: '新增內容' }));
    const menu = await screen.findByRole('menu');
    expect(
      within(menu)
        .getAllByRole('menuitem')
        .map((item) => item.textContent),
    ).toEqual(['新增檔案或相片', '提及檔案', '斜線指令']);
  });

  it('leaves the keyboard in the box after the + menu’s slash commands too', async () => {
    const { user } = await mount();
    await user.click(screen.getByRole('button', { name: '新增內容' }));
    await user.click(await screen.findByRole('menuitem', { name: '斜線指令' }));
    expect(field()).toHaveValue('/');
    await waitFor(() => expect(field()).toHaveFocus());
  });
});
