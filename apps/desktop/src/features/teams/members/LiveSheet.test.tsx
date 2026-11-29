import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { linkOf } from '@/features/claudeChat/viewer/daemonLink';
import type { MockConnection } from '@/ipc/mock';
import { goalIds, teamIds } from '@/ipc/mock/teams/samples';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { leadChatKey } from '../chat/leadChat';
import { TeamsPage } from '../TeamsPage';
import { teamsMock } from '../teamsTestKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const PERSONAL = `account:${ids.personal}`;
const MARKUP = '</b><img src=x onerror=alert(1)> & <0>done</0>';
const TITLES = { roles: '把協作改成角色團隊', scroll: '桌面版捲動卡頓' } as const;

async function open(path: string, { isPersonalIdle = false } = {}) {
  const { connection, teams } = teamsMock();
  dispose = connection.dispose;
  // Personal's one running task, from before teams, would show before the goals it leads.
  if (isPersonalIdle) await connection.client.call('team.cancel', { job: 't7k2a' });
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams };
}

/** Answers `teams.workers` with `answer` instead of the mock's own, until put back. */
function holdWorkers(connection: MockConnection, answer: () => Promise<unknown>) {
  const call = connection.client.call.bind(connection.client);
  let isHeld = true;
  connection.client.call = ((method: string, params: unknown) =>
    isHeld && method === 'teams.workers'
      ? answer()
      : call(method as never, params as never)) as typeof connection.client.call;
  return () => {
    isHeld = false;
  };
}

const personalSheet = () => screen.findByRole('dialog', { name: 'Personal 的即時對話' });

/** The tab over the live view for one of the goals Personal leads. */
const goalTab = (sheet: HTMLElement, goal: keyof typeof TITLES) =>
  within(sheet).findByRole('tab', { name: `主持「${TITLES[goal]}」` });

describe('a member’s live view', () => {
  it('shows every goal it leads and every task it runs, one at a time', async () => {
    const { user, teams } = await open(`/team?who=${PERSONAL}`, { isPersonalIdle: true });
    const sheet = await personalSheet();
    // Personal runs the two goals that are under way; the daemon lists both (`leading`).
    expect(await goalTab(sheet, 'roles')).toHaveAttribute('aria-selected', 'true');
    expect(await goalTab(sheet, 'scroll')).toHaveAttribute('aria-selected', 'false');
    expect(
      within(sheet).getByRole('log', { name: `跟監工的對話：${TITLES.roles}` }),
    ).toBeInTheDocument();
    await user.click(await goalTab(sheet, 'roles'));
    await user.keyboard('{ArrowRight}');
    expect(await goalTab(sheet, 'scroll')).toHaveFocus();
    expect(
      await within(sheet).findByRole('log', { name: `跟監工的對話：${TITLES.scroll}` }),
    ).toBeInTheDocument();

    // A task it takes on comes first among them.
    act(() =>
      teams.changeJob('tcd03', {
        state: 'working',
        helper: ids.personal,
        agent: undefined,
        runStartedAt: new Date().toISOString(),
        waiting: undefined,
      }),
    );
    const watching = await within(sheet).findByRole('tablist', { name: '正在處理的工作' });
    await waitFor(() => expect(within(watching).getAllByRole('tab')).toHaveLength(3));
    await user.keyboard('{Home}');
    const [task] = within(watching).getAllByRole('tab');
    expect(task).toHaveFocus();
    expect(task).toHaveAttribute('aria-selected', 'true');
    expect(task).not.toHaveTextContent(/^主持「/);
  });

  for (const goal of ['scroll', 'roles'] as const) {
    it(`leaves the main conversation of ${goal} as it was when it closes over it`, async () => {
      const { user } = await open(`/team?goal=${goalIds[goal]}&who=${PERSONAL}`, {
        isPersonalIdle: true,
      });
      const sheet = await personalSheet();
      await user.click(await goalTab(sheet, goal));
      await within(sheet).findByRole('log', { name: `跟監工的對話：${TITLES[goal]}` });
      const key = leadChatKey(goalIds[goal]);
      await waitFor(() => expect(linkOf(key)).not.toBeNull());
      const items = useChatStore.getState().chats[key]?.items.length ?? 0;
      expect(items).toBeGreaterThan(0);
      await user.keyboard('{Escape}');
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      await act(() => new Promise((resolve) => setTimeout(resolve, 200)));
      expect(linkOf(key)).not.toBeNull();
      expect(useChatStore.getState().chats[key]?.items.length).toBe(items);
      expect(
        screen.getByRole('log', { name: `跟監工的對話：${TITLES[goal]}` }),
      ).toBeInTheDocument();
    });
  }

  for (const [page, watched] of [
    ['scroll', 'roles'],
    ['roles', 'scroll'],
    ['roles', 'roles'],
  ] as const) {
    it(`takes 告訴監工 from ${page} to the box of ${watched}, which it watched`, async () => {
      const { user, router } = await open(`/team?goal=${goalIds[page]}&who=${PERSONAL}`, {
        isPersonalIdle: true,
      });
      const sheet = await personalSheet();
      await user.click(await goalTab(sheet, watched));
      await user.click(within(sheet).getByRole('button', { name: '告訴監工' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      await waitFor(() =>
        expect(router.state.location.search).toMatchObject({ goal: goalIds[watched] }),
      );
      expect(router.state.location.search).not.toHaveProperty('who');
      const panel = await screen.findByRole('region', { name: `監工主對話：${TITLES[watched]}` });
      const box = within(panel).getByRole('textbox', { name: '跟監工說話' });
      await waitFor(() => expect(box).toHaveFocus());
      // The conversation it watched is still the one shown.
      expect(linkOf(leadChatKey(goalIds[watched]))).not.toBeNull();
      expect(router.history.canGoBack()).toBe(false);
    });
  }

  it('shows what waits for 監工 with nothing to take back', async () => {
    const { user, teams } = await open('/team?goal=new');
    teams.holdLeadStarts(true);
    const start = await screen.findByRole('textbox', { name: '跟監工說新目標' });
    await user.type(start, '把設定頁改成兩欄{Enter}');
    const panel = await screen.findByRole('region', { name: '監工主對話：把設定頁改成兩欄' });
    const box = within(panel).getByRole('textbox', { name: '跟監工說話' });
    await user.type(box, '順便看一下 Windows{Enter}');
    const waiting = await within(panel).findByRole('region', { name: '等著送給監工的訊息' });
    expect(within(waiting).getByRole('button', { name: '撤回' })).toBeInTheDocument();

    const chip = within(await screen.findByRole('complementary', { name: '現場' }))
      .getAllByRole('button')
      .find((button) => /^Personal，/.test(button.getAttribute('aria-label') ?? ''));
    await user.click(chip as HTMLElement);
    const sheet = await personalSheet();
    await user.click(await within(sheet).findByRole('tab', { name: '主持「把設定頁改成兩欄」' }));
    const watched = await within(sheet).findByRole('region', { name: '等著送給監工的訊息' });
    expect(within(watched).getByText('順便看一下 Windows')).toBeVisible();
    expect(within(watched).queryByRole('button')).toBeNull();
  });

  it('counts the minutes on while it shows', async () => {
    vi.useFakeTimers({
      toFake: ['Date', 'setInterval', 'clearInterval'],
      shouldAdvanceTime: true,
    });
    await open(`/team?who=account:${ids.research}`);
    const sheet = await screen.findByRole('dialog', { name: 'Research 的即時對話' });
    const chip = within(sheet).getByText(/^工作中 · \d+ 分$/);
    const minutes = Number(/(\d+) 分/.exec(chip.textContent ?? '')?.[1]);
    act(() => {
      vi.advanceTimersByTime(2 * 60_000);
    });
    await waitFor(() => expect(chip).toHaveTextContent(`工作中 · ${minutes + 2} 分`));
  });

  it('says it is reading the members rather than that the member is gone', async () => {
    const { connection } = teamsMock();
    dispose = connection.dispose;
    holdWorkers(connection, () => new Promise(() => {}));
    renderWithProviders(<TeamsPage />, {
      path: `/team?who=${PERSONAL}`,
      route: '/team',
      connection,
    });
    const sheet = await screen.findByRole('dialog');
    expect(within(sheet).getByRole('status', { name: '正在讀取團隊成員…' })).toBeInTheDocument();
    expect(within(sheet).queryByText('找不到這位成員')).toBeNull();
  });

  it('says the members could not be read, and reads them again on request', async () => {
    const { connection } = teamsMock();
    dispose = connection.dispose;
    const putBack = holdWorkers(connection, () => Promise.reject(new Error('connection lost')));
    const { user } = renderWithProviders(<TeamsPage />, {
      path: `/team?who=${PERSONAL}`,
      route: '/team',
      connection,
    });
    const sheet = await screen.findByRole('dialog');
    // The query reads once more on its own before it says so.
    expect(
      await within(sheet).findByText('無法讀取團隊成員', {}, { timeout: 4000 }),
    ).toBeInTheDocument();
    expect(within(sheet).queryByText('找不到這位成員')).toBeNull();
    putBack();
    await user.click(within(sheet).getByRole('button', { name: '再試一次' }));
    expect(await personalSheet()).toBeInTheDocument();
  });

  it('says a member is gone only once the members came without it', async () => {
    await open('/team?who=agent:nobody');
    const sheet = await screen.findByRole('dialog');
    expect(await within(sheet).findByText('找不到這位成員')).toBeInTheDocument();
  });
});

describe('what members and 監工 wrote', () => {
  it('shows a hand-over as written, never as markup, each on its own line', async () => {
    const errors = vi.spyOn(console, 'error');
    const { user, teams } = await open(`/team?who=account:${ids.research}`);
    const sheet = await screen.findByRole('dialog', { name: 'Research 的即時對話' });
    act(() => {
      teams.changeJob('tcd01', { title: MARKUP });
      const at = new Date().toISOString();
      for (let one = 0; one < 2; one += 1) {
        teams.addActivity(teamIds.app, {
          at,
          role: 'coding',
          job: 'tcd01',
          worker: { worker: { account: ids.research }, name: 'Research' },
          what: {
            kind: 'handedOver',
            from: { worker: { agent: 'a4gs' }, name: 'Goose<b>' },
            contextKept: false,
          },
        });
      }
    });
    await user.click(within(sheet).getByRole('tab', { name: '交接紀錄' }));
    const lines = await within(sheet).findAllByText(`接手 Goose<b> 的「${MARKUP}」`);
    expect(lines).toHaveLength(2);
    expect(sheet.querySelector('img[src="x"]')).toBeNull();
    expect(errors.mock.calls.flat().join(' ')).not.toMatch(/same key/);
  });

  it('shows a planned task’s title as written, never as markup', async () => {
    const { teams } = await open(`/team?goal=${goalIds.roles}`);
    const plan = await screen.findByRole('region', { name: '派工計畫' });
    act(() => teams.changeJob('tcd01', { title: MARKUP }));
    expect(await within(plan).findByText(MARKUP)).toBeInTheDocument();
    expect(plan.querySelector('img[src="x"]')).toBeNull();
  });
});
