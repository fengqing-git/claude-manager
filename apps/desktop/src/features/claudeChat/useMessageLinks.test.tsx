// Which folder the files a message names are in: the tab's own, or the worktree its session went
// into, where the same file reads differently. In a window that shows another computer they are
// all on that one.
import { act, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { useInstanceBySlot } from '@/ipc/queries';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useChatStore } from './chatStore';
import { patchChat, showChat } from './chatTestKit';
import { Markdown } from './Markdown';
import { useMessageLinks } from './useMessageLinks';
import type { SessionWorktree } from './worktree/worktreeModel';

const TAB = 'tab';
const ACCOUNT = sampleInstance('work').instance;
const FOLDER = '/Users/me/Developer/app';
const WORKTREE: SessionWorktree = {
  path: `${FOLDER}/.claude/worktrees/fix-login`,
  name: 'fix-login',
  branch: 'worktree-fix-login',
  isManaged: true,
  changes: 1,
  insertions: 4,
  deletions: 2,
  ahead: 0,
};

/** Drawn once the tab's account is known: a file opens on its behalf. */
function Message({ text }: { text: string }) {
  const { openLink, openPath } = useMessageLinks(TAB);
  const isKnown = useInstanceBySlot(ACCOUNT.slot) !== undefined;
  return isKnown ? <Markdown text={text} onLink={openLink} onPath={openPath} /> : null;
}

async function message(text: string, worktree: SessionWorktree | null, isLinked = false) {
  useTerminalStore.setState({
    tabs: {
      [TAB]: {
        id: TAB,
        slot: ACCOUNT.slot,
        kind: 'claude',
        cwd: FOLDER,
        chat: true,
        title: 'app',
        phase: 'ready',
        exitCode: null,
        endedByStop: false,
        error: null,
      },
    },
  });
  showChat(TAB, { worktree });
  const { user, connection } = renderWithProviders(
    <LinkedWindowProvider value={isLinked ? mockLinkedWindow('Ada') : null}>
      <Message text={text} />
    </LinkedWindowProvider>,
  );
  const openInEditor = vi.spyOn(connection.host, 'openInEditor').mockResolvedValue();
  const file = await screen.findByRole('button');
  return { user, openInEditor, file };
}

afterEach(() => {
  toastQueue.clear();
  useTerminalStore.setState({ tabs: {} });
  useChatStore.setState({ chats: {} });
});

describe('a file a message names', () => {
  it('opens from the worktree the session is in, and from the folder once it left', async () => {
    const { user, openInEditor, file } = await message('Changed `src/login.ts:42`', WORKTREE);
    await user.click(file);
    expect(openInEditor).toHaveBeenLastCalledWith(ACCOUNT.id, `${WORKTREE.path}/src/login.ts`, 42);

    act(() => patchChat(TAB, { worktree: null }));
    await user.click(file);
    expect(openInEditor).toHaveBeenLastCalledWith(ACCOUNT.id, `${FOLDER}/src/login.ts`, 42);
  });

  it('opens a whole path as it is written, wherever the session is', async () => {
    const { user, openInEditor, file } = await message(`Read ${FOLDER}/docs/a.md`, WORKTREE);
    await user.click(file);
    expect(openInEditor).toHaveBeenCalledWith(ACCOUNT.id, `${FOLDER}/docs/a.md`, undefined);
  });

  it('is said to be on the other computer in a window that shows one', async () => {
    const { user, openInEditor, file } = await message('Changed `src/login.ts:42`', null, true);
    await user.click(file);
    expect(await screen.findByText('這個檔案在「Ada」的電腦上')).toBeInTheDocument();
    expect(screen.getByText('請到那台電腦上開啟。')).toBeInTheDocument();
    expect(openInEditor).not.toHaveBeenCalled();
  });
});
