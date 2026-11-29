import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { queryKeys } from '@/ipc/queryKeys';
import { pretendPlatform, sampleInstance } from '@/test/fixtures';
import { pressChord } from '@/test/keys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { type FooterPanel, PromptFooter } from '../PromptFooter';
import { refreshSessionWorktree } from './worktreeActions';
import type { SessionWorktree, WorktreeLaunch } from './worktreeModel';
import { useWorktreeStore } from './worktreeStore';

vi.mock('../bridgeSession', () => ({
  chooseModel: vi.fn(),
  refreshContext: vi.fn(),
  refreshUsage: vi.fn(),
}));
vi.mock('../modeControl', () => ({ switchMode: vi.fn(), syncMode: vi.fn() }));
vi.mock('../ultracodeControl', () => ({ switchUltracode: vi.fn() }));
vi.mock('./worktreeActions', () => ({ refreshSessionWorktree: vi.fn(async () => {}) }));
vi.mock('@/features/terminal/tabActions', () => ({ openTerminalTab: vi.fn() }));

const TAB = 'tab';
const SLOT = sampleInstance('work').instance.slot;
const FOLDER = '/Users/me/Developer/app';
const PATH = `${FOLDER}/.claude/worktrees/fix-login`;
const WORKTREE: SessionWorktree = {
  path: PATH,
  name: 'fix-login',
  branch: 'worktree-fix-login',
  isManaged: true,
  changes: 3,
  insertions: 42,
  deletions: 7,
  ahead: 2,
};
const LAUNCH: WorktreeLaunch = {
  name: 'fix-login',
  base: 'fresh',
  setsBase: false,
  isExisting: false,
};

function terminalTab(change: Partial<TerminalTab> = {}): TerminalTab {
  return {
    id: TAB,
    slot: SLOT,
    kind: 'claude',
    cwd: FOLDER,
    chat: true,
    title: 'app',
    phase: 'ready',
    exitCode: null,
    endedByStop: false,
    error: null,
    ...change,
  };
}

function Footer() {
  const [panel, setPanel] = useState<FooterPanel>(null);
  return <PromptFooter tabId={TAB} panel={panel} onPanelChange={setPanel} readDraft={() => null} />;
}

function inWorktree(worktree: SessionWorktree | null, change: Partial<typeof INITIAL_CHAT> = {}) {
  act(() =>
    useChatStore.setState({
      chats: {
        [TAB]: {
          ...INITIAL_CHAT,
          phase: 'active',
          model: 'claude-opus-5-5',
          worktree,
          ...change,
        },
      },
    }),
  );
}

const chip = () => screen.getByRole('button', { name: /^Worktree / });

async function footer() {
  const rendered = renderWithProviders(<Footer />);
  await screen.findByRole('button', { name: /手動核准/ });
  return rendered;
}

async function openFacts(user: Awaited<ReturnType<typeof footer>>['user']) {
  await user.click(chip());
  return screen.findByRole('dialog', { name: 'Worktree fix-login' });
}

/** The value beside a term of the popover's list. */
function fact(dialog: HTMLElement, term: string): string | null {
  const dt = within(dialog).queryByText(term, { selector: 'dt' });
  return dt?.nextElementSibling?.textContent ?? null;
}

beforeEach(() => {
  vi.clearAllMocks();
  useTerminalStore.setState({ tabs: { [TAB]: terminalTab({ worktree: LAUNCH }) } });
  useWorktreeStore.getState().update(TAB, (worktrees) => ({
    ...worktrees,
    repo: {
      state: 'ready',
      root: FOLDER,
      branch: 'feature/login-timeout',
      head: '6ab2677',
      defaultBranch: 'main',
      isIgnored: true,
    },
    repoState: 'ready',
  }));
  inWorktree(WORKTREE);
});

afterEach(() => {
  useWorktreeStore.getState().remove(TAB);
  useTerminalStore.setState({ tabs: {} });
  useChatStore.setState({ chats: {} });
});

describe('the worktree chip', () => {
  it('is there only while the session is in a worktree', async () => {
    inWorktree(null);
    await footer();
    expect(screen.queryByRole('button', { name: /^Worktree / })).toBeNull();

    inWorktree(WORKTREE);
    expect(chip()).toHaveAccessibleName('Worktree fix-login');
    expect(chip()).toHaveTextContent('fix-login');
  });

  it('keeps a long name short, and the whole of it in its name and tooltip', async () => {
    const name = 'refactor-the-session-store';
    inWorktree({ ...WORKTREE, name });
    const { user } = await footer();
    expect(chip()).toHaveTextContent('refactor-the-sessi…');
    expect(chip()).toHaveAccessibleName(`Worktree ${name}`);
    // Where the card is narrow the chip is only its mark: the tooltip names it.
    await user.tab();
    act(() => chip().focus());
    expect(await screen.findByRole('tooltip')).toHaveTextContent(`Worktree ${name}`);
  });

  it('tells the branch, where it started, where it is and what changed, read again on opening', async () => {
    const { user } = await footer();
    const dialog = await openFacts(user);
    expect(refreshSessionWorktree).toHaveBeenCalledWith(TAB);
    expect(fact(dialog, '分支')).toBe('worktree-fix-login');
    expect(fact(dialog, '起點')).toBe('main');
    expect(fact(dialog, '路徑')).toBe('~/Developer/app/.claude/worktrees/fix-login');
    expect(fact(dialog, '目前的變更')).toBe('3 個檔案 · +42 −7');
  });

  it.each([
    [{ changes: 0, insertions: 0, deletions: 0 }, '沒有變更'],
    [{ changes: null, insertions: null, deletions: null }, '讀不到'],
  ] as const)('says %j as "%s"', async (work, text) => {
    inWorktree({ ...WORKTREE, ...work });
    const { user } = await footer();
    expect(fact(await openFacts(user), '目前的變更')).toBe(text);
  });

  it('says there is no branch for a detached worktree', async () => {
    inWorktree({ ...WORKTREE, branch: null });
    const { user } = await footer();
    expect(fact(await openFacts(user), '分支')).toBe('沒有分支');
  });

  it('says what git is still reading is on its way, then what it could not read', async () => {
    let finish = () => {};
    vi.mocked(refreshSessionWorktree).mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    inWorktree({ ...WORKTREE, changes: null, insertions: null, deletions: null, ahead: null });
    const { user } = await footer();
    const dialog = await openFacts(user);
    expect(fact(dialog, '目前的變更')).toBe('讀取中…');
    expect(fact(dialog, '分支')).toBe('worktree-fix-login');
    await act(async () => finish());
    expect(fact(dialog, '目前的變更')).toBe('讀不到');
  });

  it('names no branch for a worktree known only by its directory', async () => {
    let finish = () => {};
    vi.mocked(refreshSessionWorktree).mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    const unknown = { changes: null, insertions: null, deletions: null, ahead: null };
    inWorktree({ ...WORKTREE, ...unknown, branch: null, isGuessed: true });
    const { user } = await footer();
    const dialog = await openFacts(user);
    expect(fact(dialog, '分支')).toBe('讀取中…');
    await act(async () => finish());
    expect(fact(dialog, '分支')).toBe('讀不到');
    expect(fact(dialog, '路徑')).toBe('~/Developer/app/.claude/worktrees/fix-login');
  });

  it.each([
    ['the current branch, as the session says', { baseRef: 'head' as const }, LAUNCH, '目前的分支'],
    ['the launch, before the session says', {}, { ...LAUNCH, base: 'head' as const }, '目前的分支'],
    ['the default start, unnamed', {}, LAUNCH, '預設起點'],
  ])('names where it started: %s', async (_case, chat, launch, base) => {
    useTerminalStore.setState({ tabs: { [TAB]: terminalTab({ worktree: launch }) } });
    useWorktreeStore.getState().update(TAB, (worktrees) => ({
      ...worktrees,
      repo: worktrees.repo && { ...worktrees.repo, defaultBranch: null },
    }));
    inWorktree(WORKTREE, chat);
    const { user } = await footer();
    expect(fact(await openFacts(user), '起點')).toBe(base);
  });

  it.each([
    ['an existing worktree it opened', { worktree: { ...LAUNCH, isExisting: true } }],
    ['a worktree Claude went into', {}],
  ])('does not guess where %s started', async (_case, tab) => {
    useTerminalStore.setState({ tabs: { [TAB]: terminalTab(tab) } });
    const { user } = await footer();
    const dialog = await openFacts(user);
    expect(fact(dialog, '起點')).toBeNull();
    expect(fact(dialog, '分支')).toBe('worktree-fix-login');
  });

  it('opens the worktree in a shell tab and in the editor, and copies its path', async () => {
    const { user, connection, queryClient } = await footer();
    const openInEditor = vi.spyOn(connection.host, 'openInEditor').mockResolvedValue();
    const copyText = vi.spyOn(connection.host, 'copyText').mockResolvedValue();

    let dialog = await openFacts(user);
    await user.click(within(dialog).getByRole('button', { name: '在終端機開啟' }));
    expect(openTerminalTab).toHaveBeenCalledWith(SLOT, 'shell', PATH);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    // The editor is asked on behalf of the tab's account, known a moment after the page draws.
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.instances)).toBeDefined());
    dialog = await openFacts(user);
    await user.click(within(dialog).getByRole('button', { name: '用編輯器開啟' }));
    expect(openInEditor).toHaveBeenCalledWith(sampleInstance('work').instance.id, PATH, undefined);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    dialog = await openFacts(user);
    await user.click(within(dialog).getByRole('button', { name: '複製路徑' }));
    expect(copyText).toHaveBeenCalledWith(PATH);
    // Copying keeps the panel open and says it was done in the button's place.
    expect(await within(dialog).findByRole('button', { name: '已複製' })).toBeInTheDocument();
  });

  it('closes on Esc and gives the keyboard back to the chip', async () => {
    const { user } = await footer();
    await openFacts(user);
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(chip()).toHaveFocus());
  });

  it('is one of the footer’s panels: opening another closes it', async () => {
    pretendPlatform('mac');
    const { user } = await footer();
    await openFacts(user);
    fireEvent.keyDown(document.activeElement ?? document.body, pressChord('⇧⌘M'));
    expect(await screen.findByRole('menu')).toHaveAttribute('aria-label', '權限模式');
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Worktree fix-login' })).toBeNull(),
    );
  });

  it('closes by itself when Claude leaves the worktree', async () => {
    const { user } = await footer();
    await openFacts(user);
    inWorktree(null);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    // Coming back does not open it again.
    inWorktree(WORKTREE);
    expect(chip()).toHaveAttribute('aria-expanded', 'false');
  });
});
