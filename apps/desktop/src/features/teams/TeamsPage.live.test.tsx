import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { linkOf } from '@/features/claudeChat/viewer/daemonLink';
import type { MockConnection } from '@/ipc/mock';
import { goalIds, teamIds } from '@/ipc/mock/teams/samples';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { leadChatKey } from './chat/leadChat';
import { TeamsPage } from './TeamsPage';
import { teamsMock } from './teamsTestKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

function open(path: string) {
  const { connection, teams } = teamsMock();
  dispose = connection.dispose;
  const calls = spy(connection);
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams, calls };
}

/** Every call the page makes, by method and parameters. */
function spy(connection: MockConnection): unknown[][] {
  const calls: unknown[][] = [];
  const call = connection.client.call.bind(connection.client);
  connection.client.call = ((method: string, params: unknown) => {
    calls.push([method, params]);
    return call(method as never, params as never);
  }) as typeof connection.client.call;
  return calls;
}

describe('the main conversation', () => {
  it('shows 監工’s conversation with its plan and the lines where hands changed', async () => {
    const { user, router } = open(`/team?goal=${goalIds.roles}`);
    expect(await screen.findByText(/調研和設計同時開始/)).toBeInTheDocument();
    const plan = await screen.findByRole('region', { name: '派工計畫' });
    expect(within(plan).getByText('6 個任務')).toBeInTheDocument();
    expect(within(plan).getByText('1 進行中 · 2 等待 · 1 待驗收 · 2 排隊')).toBeInTheDocument();
    // A row a task, each with its role and where it stands.
    expect(within(plan).getAllByRole('listitem')).toHaveLength(6);
    expect(
      within(plan).getByRole('button', {
        name: /^依角色派工與換人續接，程式設計，\d+ 分鐘，後端 · Research 擅長，額度剩 60%$/,
      }),
    ).toBeInTheDocument();
    expect(
      within(plan).getByRole('button', {
        name: /^團隊、角色與成員的資料結構，程式設計，等額度 · /,
      }),
    ).toBeInTheDocument();
    expect(
      within(plan).getByRole('button', {
        name: '換人與續接的整合測試，測試，等程式設計完成，測試 · 等待安排',
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/Work 5 小時額度用完，改由 Personal 擔任監工，對話接續/),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/Client A 7 天額度用完，程式設計改由 Research 續接/),
    ).toBeInTheDocument();
    // A task opens its sheet over the conversation, which stays.
    await user.click(within(plan).getByRole('button', { name: /^依角色派工與換人續接，/ }));
    await waitFor(() => expect(router.state.location.search).toMatchObject({ job: 'tcd01' }));
    expect(router.state.location.search).not.toHaveProperty('tab', 'board');
  });

  it('watches the conversation again on the new lead and says who took over', async () => {
    const { teams } = open(`/team?goal=${goalIds.scroll}`);
    expect(await screen.findByText(/先讓程式設計改成兩張畫面同時傳/)).toBeInTheDocument();
    const key = leadChatKey(goalIds.scroll);
    expect(linkOf(key)?.chat.instance).toBe(ids.personal);
    teams.handOverLead(goalIds.scroll);
    await waitFor(() =>
      expect(
        screen.getByText(/Personal 5 小時額度用完，改由 Research 擔任監工，對話接續/),
      ).toBeInTheDocument(),
    );
    await waitFor(() => expect(linkOf(key)?.chat.instance).toBe(ids.research));
    expect(screen.getByText(/Research 執行中/)).toBeInTheDocument();
    // The conversation itself is still there, from the new lead's account.
    expect(await screen.findByText(/先讓程式設計改成兩張畫面同時傳/)).toBeInTheDocument();
  });

  it('sends what the person says to 監工 and shows the answer', async () => {
    const { user, calls } = open(`/team?goal=${goalIds.scroll}`);
    await screen.findByText(/先讓程式設計改成兩張畫面同時傳/);
    const box = screen.getByRole('textbox', { name: '跟監工說話' });
    await user.type(box, '順便看一下 Windows{Enter}');
    await waitFor(() =>
      expect(calls).toContainEqual([
        'chat.command',
        expect.objectContaining({
          action: expect.objectContaining({ kind: 'send', text: '順便看一下 Windows' }),
        }),
      ]),
    );
    expect(await screen.findByText('順便看一下 Windows')).toBeInTheDocument();
    expect(
      await screen.findByText(/收到「順便看一下 Windows」/, {}, { timeout: 4000 }),
    ).toBeInTheDocument();
  });

  it('starts a goal from what the person tells 監工 first', async () => {
    const { user, calls } = open('/team?goal=new');
    const box = await screen.findByRole('textbox', { name: '跟監工說新目標' });
    await user.type(box, '把設定頁改成兩欄{Enter}');
    await waitFor(() =>
      expect(calls).toContainEqual([
        'teams.startGoal',
        { team: teamIds.app, text: '把設定頁改成兩欄' },
      ]),
    );
    const goals = await screen.findByRole('navigation', { name: '目標' });
    expect(await within(goals).findByRole('button', { name: /^把設定頁改成兩欄/ })).toHaveAttribute(
      'aria-current',
      'true',
    );
  });
});

describe('a member', () => {
  it('shows what it is doing live, read-only, and takes the person to 監工 to change it', async () => {
    const research = `account:${ids.research}`;
    const { user, router } = open(`/team?tab=members&who=${research}`);
    const sheet = await screen.findByRole('dialog', { name: 'Research 的即時對話' });
    expect(within(sheet).getByRole('heading', { name: 'Research', level: 2 })).toBeInTheDocument();
    expect(within(sheet).getByText(/^工作中 · \d+ 分$/)).toBeInTheDocument();
    expect(within(sheet).getByText('依角色派工與換人續接')).toBeInTheDocument();
    expect(within(sheet).getByRole('tab', { name: '即時對話' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    expect(await within(sheet).findByText(/^監工派的任務 · /)).toBeInTheDocument();
    // It only watches: no box to write into the task, no pause here.
    expect(within(sheet).queryByRole('textbox')).toBeNull();
    expect(within(sheet).queryByRole('button', { name: '暫停任務' })).toBeNull();
    expect(within(sheet).getByText(/^同時 \d+\/\d+$/)).toBeInTheDocument();

    await user.click(within(sheet).getByRole('tab', { name: /^它的任務/ }));
    expect(
      await within(sheet).findByRole('button', { name: /依角色派工與換人續接/ }),
    ).toBeVisible();
    await user.click(within(sheet).getByRole('tab', { name: '交接紀錄' }));
    expect(
      await within(sheet).findByText('接手 Client A 的「依角色派工與換人續接」，對話接續'),
    ).toBeInTheDocument();

    await user.click(within(sheet).getByRole('button', { name: '告訴監工' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(router.state.location.search).not.toHaveProperty('who');
    const box = await screen.findByRole('textbox', { name: '跟監工說話' });
    await waitFor(() => expect(box).toHaveFocus());
  });

  it('closes on Escape and says when nothing is under way', async () => {
    const { user } = open('/team?who=agent:a2cl');
    const sheet = await screen.findByRole('dialog', { name: /的即時對話$/ });
    expect(sheet).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});
