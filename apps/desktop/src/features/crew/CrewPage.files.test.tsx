// Files and folders the crew's page names: opened on this computer, or said to be on the other one
// where the window shows another computer.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { addItems } from '@/features/claudeChat/chatTestKit';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { goalIds, type MockCrew } from '@/ipc/mock/crew';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from './CrewPage';
import { leadChatKey, taskChatKey } from './chat/watchedChat';
import { crewMock, findLead, findTask } from './crewTestKit';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  toastQueue.clear();
  dispose?.();
  dispose = null;
});

function open(path: string, isLinked: boolean, prepare: (crew: MockCrew) => void = () => {}) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  prepare(crew);
  const openInEditor = vi.spyOn(connection.host, 'openInEditor').mockResolvedValue();
  const revealInFinder = vi.spyOn(connection.host, 'revealInFinder').mockResolvedValue();
  const { user } = renderWithProviders(
    <LinkedWindowProvider value={isLinked ? mockLinkedWindow('Ada') : null}>
      <CrewPage />
    </LinkedWindowProvider>,
    { path, route: '/team', connection },
  );
  return { user, crew, openInEditor, revealInFinder };
}

const WORDS = '寫在 `docs/plan.md:12`。';

/** One more item in the conversation under `key`, once what was said before is read. */
async function adds(key: string, item: ChatItem) {
  await waitFor(() => expect(useChatStore.getState().chats[key]?.items.length).toBeGreaterThan(0));
  act(() => addItems(key, item));
}
const says = (key: string) => adds(key, { kind: 'assistant', id: 'names-a-file', text: WORDS });

describe('a file 駕駛員 names', () => {
  const PATH = `/team?goal=${goalIds.signIn}`;

  it('opens in the editor from the goal’s folder, as its account sees it', async () => {
    const { user, crew, openInEditor } = open(PATH, false);
    const lead = await findLead();
    await says(leadChatKey(goalIds.signIn));
    await user.click(await within(lead).findByRole('button', { name: /plan\.md/ }));
    const goal = crew.goal(goalIds.signIn);
    expect(openInEditor).toHaveBeenCalledWith(
      goal.chat?.instance,
      `${goal.folder}/docs/plan.md`,
      12,
    );
  });

  it('opens from a plan it made, which the chat draws, too', async () => {
    const { user, crew, openInEditor } = open(PATH, false);
    const lead = await findLead();
    await adds(leadChatKey(goalIds.signIn), {
      kind: 'request',
      id: 'names-a-file',
      request: 'plan',
      tool: 'ExitPlanMode',
      input: { plan: WORDS },
      canRemember: false,
      state: 'allowed',
      summary: '',
      suggestions: [],
    });
    await user.click(await within(lead).findByRole('button', { name: /計畫/, expanded: false }));
    await user.click(await within(lead).findByRole('button', { name: /plan\.md/ }));
    const goal = crew.goal(goalIds.signIn);
    expect(openInEditor.mock.calls).toEqual([
      [goal.chat?.instance, `${goal.folder}/docs/plan.md`, 12],
    ]);
  });

  it('is said to be on the other computer that the window shows', async () => {
    const { user, openInEditor } = open(PATH, true);
    const lead = await findLead();
    await says(leadChatKey(goalIds.signIn));
    await user.click(await within(lead).findByRole('button', { name: /plan\.md/ }));
    expect(await screen.findByText('這個檔案在「Ada」的電腦上')).toBeInTheDocument();
    expect(openInEditor).not.toHaveBeenCalled();
  });
});

describe('a file a member names', () => {
  it('opens from the goal’s folder where its task has none of its own', async () => {
    const { user, crew, openInEditor } = open(
      '/team?project=g1cmdv&task=t00002&at=middle',
      false,
      (mock) => {
        delete mock.task('t00002').worktree;
      },
    );
    const view = within(await findTask('登入頁表單樣式'));
    await says(taskChatKey('t00002'));
    await user.click(await view.findByRole('button', { name: /plan\.md/ }));
    const { worker } = crew.task('t00002');
    expect(openInEditor.mock.calls).toEqual([
      [
        'account' in worker ? worker.account : null,
        `${crew.goal(goalIds.signIn).folder}/docs/plan.md`,
        12,
      ],
    ]);
  });
});

describe('a file an agent on this computer names', () => {
  const PATH = '/team?project=g1cmdv&task=t00006&at=middle';
  const names = (crew: MockCrew) =>
    crew.transcripts.append('t00006', [{ kind: 'text', text: WORDS }]);

  it('opens from its task’s work folder, as 駕駛員’s account sees it', async () => {
    const { user, crew, openInEditor } = open(PATH, false, names);
    const view = within(await findTask('登入失敗次數限制'));
    await user.click(await view.findByRole('button', { name: /plan\.md/ }));
    const { worktree } = crew.task('t00006');
    const { folders, members } = crew.project(crew.task('t00006').project);
    const lead = members.find((member) => member.isLead)?.worker;
    expect(openInEditor.mock.calls).toEqual([
      [
        lead && 'account' in lead ? lead.account : null,
        `${worktree}/docs/plan.md`,
        12,
        expect.arrayContaining([...folders, worktree]),
      ],
    ]);
  });

  it('is a folder, too, which opens without the slash at its end', async () => {
    const { user, crew, openInEditor } = open(PATH, false, (mock) =>
      mock.transcripts.append('t00006', [{ kind: 'text', text: '都在 `src/auth/` 裡。' }]),
    );
    const view = within(await findTask('登入失敗次數限制'));
    await user.click(await view.findByRole('button', { name: 'src/auth/' }));
    expect(openInEditor.mock.calls.map(([, path]) => path)).toEqual([
      `${crew.task('t00006').worktree}/src/auth`,
    ]);
  });

  it('opens from the goal’s folder without one', async () => {
    const { user, crew, openInEditor } = open(PATH, false, (mock) => {
      names(mock);
      delete mock.task('t00006').worktree;
    });
    const view = within(await findTask('登入失敗次數限制'));
    await user.click(await view.findByRole('button', { name: /plan\.md/ }));
    expect(openInEditor.mock.calls.map(([, path]) => path)).toEqual([
      `${crew.goal(goalIds.signIn).folder}/docs/plan.md`,
    ]);
  });

  it('is said to be on the other computer that the window shows', async () => {
    const { user, openInEditor, revealInFinder } = open(PATH, true, names);
    const view = within(await findTask('登入失敗次數限制'));
    await user.click(await view.findByRole('button', { name: /plan\.md/ }));
    expect(await screen.findByText('這個檔案在「Ada」的電腦上')).toBeInTheDocument();
    expect(openInEditor).not.toHaveBeenCalled();
    expect(revealInFinder).not.toHaveBeenCalled();
  });
});

describe('a task’s work folder', () => {
  const PATH = '/team?project=g1cmdv&task=t00006&at=middle';

  async function openFolder(isLinked: boolean) {
    const opened = open(PATH, isLinked);
    const view = within(await findTask('登入失敗次數限制'));
    await opened.user.click(view.getByRole('button', { name: '更多' }));
    await opened.user.click(await screen.findByRole('menuitem', { name: '打開資料夾' }));
    return opened;
  }

  it('shows in Finder on the computer it is on', async () => {
    const { crew, revealInFinder } = await openFolder(false);
    expect(revealInFinder.mock.calls).toEqual([[crew.task('t00006').worktree]]);
    expect(screen.queryByText(/的電腦上$/)).toBeNull();
  });

  it('is said to be on the other computer that the window shows', async () => {
    const { revealInFinder } = await openFolder(true);
    expect(await screen.findByText('這個資料夾在「Ada」的電腦上')).toBeInTheDocument();
    expect(revealInFinder).not.toHaveBeenCalled();
  });
});
