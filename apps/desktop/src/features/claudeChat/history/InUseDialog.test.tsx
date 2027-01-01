// The question before a conversation open somewhere else goes on here, and the way to the account
// that has it from every place that asks.
import { act, screen, waitFor, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { goToChat } from '@/features/deskNotices/goToChat';
import { NoticePlaces } from '@/features/deskNotices/NoticePlaces';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { useSidebarStore } from '@/features/sidebar/sidebarStore';
import { TabContent } from '@/features/terminal/TabContent';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DaemonClient } from '@/ipc/client';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { mockSessionId } from '@/ipc/mock/scripts/chatHistory';
import { useInstanceById } from '@/ipc/queries';
import type { OpenConversation, Provider } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { forgetChat, noteFolder } from '../chatTabs';
import { WorktreeList } from '../worktree/WorktreeList';
import type { WorktreeRow } from '../worktree/worktreeModel';
import { useWorktreeStore } from '../worktree/worktreeStore';
import { InUseDialog, type OpenPlace } from './InUseDialog';
import { PreviewBar } from './SessionPreview';

vi.mock('@/features/terminal/TerminalView', () => ({ TerminalView: () => null }));

/** In the lists of both Work, which asks, and Personal, which has it open. */
const SESSION = mockSessionId(2);
const TITLE = '深色模式按鈕對比不足';
const FOLDER = '/Users/me/Developer/app';
const TAB = 'tab';
const FORK = '分岔成新的對話';
const HERE_TOO = '在這裡也繼續';
const work = sampleInstance('work');
const terminals = () => useTerminalStore.getState();

afterEach(() => {
  terminals().closeAll();
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useWorktreeStore.setState({ tabs: {} });
  forgetChat(TAB);
  vi.restoreAllMocks();
});

const at = (instance: string, change: Partial<OpenPlace> = {}): OpenPlace => ({
  instance,
  busy: false,
  chat: { instance, session: SESSION },
  ...change,
});

describe('the question', () => {
  async function ask(places: readonly OpenPlace[], provider: Provider = 'claude') {
    const pressed = { onFork: vi.fn(), onTakeOver: vi.fn(), onDismiss: vi.fn() };
    const { user } = renderWithProviders(
      <InUseDialog places={places} provider={provider} {...pressed} />,
    );
    const dialog = await screen.findByRole('alertdialog');
    await waitFor(() => expect(dialog).toHaveAccessibleName(/\S/));
    const buttons = () => within(dialog).getAllByRole('button');
    const names = () => buttons().map((button) => button.textContent);
    const primary = () => buttons().filter((button) => button.dataset.variant === 'primary');
    return { ...pressed, user, dialog, names, primary };
  }

  it.each([
    ['claude', 'Claude'],
    ['antigravity', 'Antigravity'],
  ] as const)('says who is at work there, with %s', async (provider, name) => {
    const { dialog } = await ask([at(ids.personal, { busy: true })], provider);
    expect(dialog).toHaveAccessibleName(`${name} 正在 Personal 回覆這段對話`);
  });

  it('leads to the account that has it, before it forks', async () => {
    const { dialog, names, primary } = await ask([at(ids.personal)]);
    expect(dialog).toHaveAccessibleName('這段對話正在 Personal 使用中');
    await waitFor(() => expect(names()).toEqual(['取消', FORK, '前往 Personal', HERE_TOO]));
    expect(primary().map((button) => button.textContent)).toEqual(['前往 Personal']);
    expect(primary()[0]).toHaveFocus();
  });

  it('leads to the one that is replying, else to the first', async () => {
    const { names } = await ask([at(ids.research), at(ids.personal, { busy: true })]);
    await waitFor(() => expect(names()).toContain('前往 Personal'));
    expect(names()).not.toContain('前往 Research');
  });

  it('leads to the first when none is replying', async () => {
    const { names } = await ask([{ busy: false }, at(ids.research), at(ids.personal)]);
    await waitFor(() => expect(names()).toContain('前往 Research'));
    expect(names()).not.toContain('前往 Personal');
  });

  it.each<[where: string, places: OpenPlace[]]>([
    ['this computer’s own Claude Code', [{ busy: false }]],
    ['a Claude Desktop', [{ instance: ids.personal, busy: false, desktop: true }]],
    ['a Claude Desktop that may have it', [{ instance: ids.work, busy: false, isUnsure: true }]],
    ['an account that is gone', [at('0192f7a0-0006-7000-8001-0000000000ff')]],
    ['this computer, which replies, and an account', [{ busy: true }, at(ids.personal)]],
  ])('forks first when it is open in %s', async (_where, places) => {
    const { names, primary } = await ask(places);
    // Whichever accounts there are has been heard by the time the place has its name.
    expect(names()).toEqual(['取消', FORK, HERE_TOO]);
    expect(primary().map((button) => button.textContent)).toEqual([FORK]);
    expect(primary()[0]).toHaveFocus();
  });

  it('says what going on here too does, and leaves that out of the way', async () => {
    const { dialog, user, onTakeOver, onFork } = await ask([at(ids.personal)]);
    expect(dialog).toHaveAccessibleDescription(
      '分岔會帶著目前為止的內容另開一段新的對話，原本的不受影響。',
    );
    const here = within(dialog).getByRole('button', { name: HERE_TOO });
    expect(here).toHaveAccessibleDescription(
      '在這裡也繼續的話，那邊不會停下：兩邊同時寫，內容會交錯在一起。想只在這裡寫，先到那邊把它停掉。',
    );
    expect(here).toHaveAttribute('data-variant', 'ghost');
    expect(here.parentElement).not.toBe(
      within(dialog).getByRole('button', { name: FORK }).parentElement,
    );
    await user.click(here);
    expect(onTakeOver).toHaveBeenCalledOnce();
    expect(onFork).not.toHaveBeenCalled();
  });

  it.each<[where: string, place: OpenPlace]>([
    ['anywhere else', { busy: false, isUnsure: true }],
    ['in a Claude Desktop', { instance: ids.work, busy: false, desktop: true, isUnsure: true }],
  ])('only says that it can’t tell whether it is open %s', async (_where, place) => {
    const { dialog, names, user, onTakeOver } = await ask([place]);
    expect(dialog).toHaveAccessibleName('還不能確定這段對話有沒有開在別處');
    expect(dialog).toHaveAccessibleDescription(
      '請稍後再試，或先分岔：帶著目前為止的內容另開一段新的對話，原本的不受影響。',
    );
    expect(names()).toEqual(['取消', FORK, HERE_TOO]);
    const here = within(dialog).getByRole('button', { name: HERE_TOO });
    expect(here).toHaveAccessibleDescription('如果它正開在別處，兩邊會同時寫，內容會交錯在一起。');
    // No word of a place that has it: there may be none.
    expect(dialog).not.toHaveTextContent(/使用中|那邊|桌面版/);
    await user.click(here);
    expect(onTakeOver).toHaveBeenCalledOnce();
  });

  it('goes from button to button with Tab, and Esc cancels', async () => {
    const { user, names, onDismiss, onFork, onTakeOver } = await ask([at(ids.personal)]);
    await waitFor(() => expect(names()).toContain('前往 Personal'));
    const passed = [document.activeElement?.textContent];
    for (let press = 0; press < 4; press += 1) {
      await user.tab();
      passed.push(document.activeElement?.textContent);
    }
    expect(passed).toEqual(['前往 Personal', HERE_TOO, '取消', FORK, '前往 Personal']);
    await user.keyboard('{Escape}');
    expect(onDismiss).toHaveBeenCalledOnce();
    expect(onFork).not.toHaveBeenCalled();
    expect(onTakeOver).not.toHaveBeenCalled();
  });

  it('puts no space before a name that needs none', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('instance.update', {
      id: ids.personal,
      patch: { name: '私人' },
    });
    renderWithProviders(
      <InUseDialog
        places={[at(ids.personal)]}
        provider="claude"
        onFork={vi.fn()}
        onTakeOver={vi.fn()}
        onDismiss={vi.fn()}
      />,
      { connection },
    );
    expect(await screen.findByRole('button', { name: '前往私人' })).toBeInTheDocument();
  });
});

/** Everything in Work as a person left it: its tabs, and how each of them is. */
const workTabs = () => {
  const { order, tabs } = terminals();
  return (order[1] ?? []).map((id) => tabs[id]);
};

const FIX: WorktreeRow = {
  path: `${FOLDER}/.claude/worktrees/fix-login`,
  name: 'fix-login',
  branch: 'worktree-fix-login',
  changes: 0,
  ahead: 0,
  lastActiveAt: Date.now(),
  session: SESSION,
  isBusy: false,
  isLocked: false,
};

function openFailedTab(code: 'conversation_in_use' | 'engine_signed_out'): void {
  const id = terminals().openTab(1, 'claude', FOLDER, { chat: true, resume: SESSION });
  terminals().updateTab(id, { phase: 'failed', error: apiError(code, 'no', { engine: 'cli' }) });
}

/** Work's tab, with the account as it is now. */
function Shown() {
  const tab = useTerminalStore((state) => state.tabs[state.active[1] ?? '']);
  const view = useInstanceById(ids.work);
  return tab && view ? <TabContent tab={tab} view={view} /> : null;
}

describe('the way to the account that has it', () => {
  let holder = '';
  beforeEach(() => {
    // Personal has it in a tab, behind another one.
    holder = terminals().openTab(2, 'claude', FOLDER, { chat: true, resume: SESSION });
    terminals().openTab(2, 'shell', FOLDER);
  });

  function open(
    ui: ReactNode,
    places: OpenConversation[] = [{ instance: ids.personal, busy: true }],
  ) {
    const connection = createMockConnection({
      live: false,
      latency: 0,
      sampleConversations: true,
    });
    const real = connection.client.call.bind(connection.client);
    vi.spyOn(connection.client, 'call').mockImplementation(((method, params) =>
      method === 'conversations.inUse'
        ? Promise.resolve(places)
        : real(method, params)) as DaemonClient['call']);
    const view = renderWithProviders(
      <>
        <NoticePlaces />
        {ui}
      </>,
      { connection, path: '/hardware' },
    );
    return { ...view, path: () => view.router.state.location.pathname };
  }
  type Opened = ReturnType<typeof open>;

  const cases: [from: string, ui: () => ReactNode, ask: (view: Opened) => Promise<void>][] = [
    [
      'the list',
      () => <TerminalArea view={work} />,
      async ({ user }) => {
        const list = await screen.findByRole('treegrid', { name: '對話列表' });
        await user.click(await within(list).findByText(TITLE));
      },
    ],
    [
      'a past conversation',
      () => (
        <PreviewBar
          tabId={TAB}
          preview={{
            session: { id: SESSION, title: TITLE, prompt: '', updatedAt: Date.now() },
            requestId: 'r',
            state: 'ready',
            items: [],
            isPartial: false,
          }}
        />
      ),
      async ({ user }) => {
        await user.click(await screen.findByRole('button', { name: '繼續這段對話' }));
      },
    ],
    [
      'a tab that could not start it',
      () => {
        openFailedTab('conversation_in_use');
        return <Shown />;
      },
      async ({ user }) => {
        const [retry] = await screen.findAllByRole('button', { name: '重試' });
        await user.click(retry as HTMLElement);
      },
    ],
    [
      'a tab that was to go on with another sign-in',
      () => {
        openFailedTab('engine_signed_out');
        return <Shown />;
      },
      async ({ user, connection }) => {
        act(() => connection.scenarios.engines(1, 'desktopReady'));
        await user.click(await screen.findByRole('button', { name: /^改用桌面版.*繼續$/ }));
      },
    ],
    [
      'the worktrees',
      () => {
        useWorktreeStore.getState().update(TAB, (worktrees) => ({
          ...worktrees,
          rows: [FIX],
          listState: 'ready',
          hasDetail: true,
        }));
        return <WorktreeList tabId={TAB} />;
      },
      async ({ user }) => {
        await user.click(await screen.findByRole('button', { name: '接回對話' }));
      },
    ],
    [
      'a card of the notice window',
      () => null,
      async ({ connection }) => {
        const chat = { instance: ids.work, session: SESSION };
        act(() => connection.host.simulateNoticeOpen({ kind: 'chat', chat }));
      },
    ],
  ];

  it.each(cases)('starts at %s, and leaves nothing half open there', async (_from, ui, ask) => {
    noteFolder(TAB, ids.work, FOLDER);
    const view = open(ui());
    const before = workTabs();
    await ask(view);
    const dialog = await screen.findByRole('alertdialog', {
      name: 'Claude 正在 Personal 回覆這段對話',
    });
    const go = await within(dialog).findByRole('button', { name: '前往 Personal' });
    await waitFor(() => expect(go).toHaveFocus());
    await view.user.click(go);
    await waitFor(() => expect(view.path()).toBe('/accounts/2'));
    await waitFor(() => expect(terminals().active[2]).toBe(holder));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(terminals().order[2]).toHaveLength(2);
    expect(workTabs()).toEqual(before);
    view.unmount();
  });

  it('is not offered in the account that asks', async () => {
    const view = open(<TerminalArea view={work} />, [{ instance: ids.work, busy: false }]);
    const list = await screen.findByRole('treegrid', { name: '對話列表' });
    await view.user.click(await within(list).findByText(TITLE));
    const dialog = await screen.findByRole('alertdialog', { name: '這段對話正在 Work 使用中' });
    expect(within(dialog).queryByRole('button', { name: /^前往/ })).toBeNull();
    expect(within(dialog).getByRole('button', { name: FORK })).toHaveFocus();
    view.unmount();
  });

  it('works in the window of a linked computer, among its accounts', async () => {
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    const { router, unmount } = renderWithProviders(
      <LinkedWindowProvider value={mockLinkedWindow('Ada')}>
        <NoticePlaces />
      </LinkedWindowProvider>,
      { connection, path: '/hardware' },
    );
    await waitFor(() => expect(router.state.status).toBe('idle'));
    act(() => goToChat({ instance: ids.personal, session: SESSION }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/accounts/2'));
    await waitFor(() => expect(terminals().active[2]).toBe(holder));
    unmount();
  });
});
