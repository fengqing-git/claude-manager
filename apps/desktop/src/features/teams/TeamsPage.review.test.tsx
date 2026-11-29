import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { DaemonError } from '@/ipc/errors';
import type { MockConnection } from '@/ipc/mock';
import { goalIds, sampleRoleJobs, teamIds } from '@/ipc/mock/teams/samples';
import type { TeamJob } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LANE_PAGE } from './board/RoleLane';
import { TeamsPage } from './TeamsPage';
import { teamsMock } from './teamsTestKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

function open(path: string, prepare?: (connection: MockConnection) => void) {
  const { connection, teams } = teamsMock();
  dispose = connection.dispose;
  prepare?.(connection);
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams };
}

/** Reading `method` fails, and so does the one automatic retry, until the person asks again. */
function failFirstReads(connection: MockConnection, method: string) {
  const call = connection.client.call.bind(connection.client);
  let failures = 0;
  connection.client.call = ((name: string, params: unknown) => {
    if (name === method && failures < 2) {
      failures += 1;
      return Promise.reject(new Error('gone for a moment'));
    }
    return call(name as never, params as never);
  }) as typeof connection.client.call;
}

/** A copy of a sample task under a new id, changed as given. */
function sampleLike(id: string, patch: Partial<TeamJob>): TeamJob {
  const base = sampleRoleJobs(Date.now()).find((job) => job.id === 'tts02');
  if (!base) throw new Error('the samples have no tts02');
  return { ...structuredClone(base), id, ...patch };
}

describe('the 協作 page after review', () => {
  it('opens a task in its own team when the link names another', async () => {
    const { router } = open(`/team?team=${teamIds.work}&tab=board&job=tcd01`);
    await waitFor(() =>
      expect(router.state.location.search).toMatchObject({ team: teamIds.app, job: 'tcd01' }),
    );
    expect(
      await screen.findByRole('heading', { name: '依角色派工與換人續接', level: 2 }),
    ).toBeInTheDocument();
    // The task's sheet hides the page behind it from assistive tech while it is open.
    expect(
      screen.getByRole('heading', { name: /Claude Manager 開發/, level: 1, hidden: true }),
    ).toBeInTheDocument();
  });

  it('says a tab could not be read and reads it again on request', async () => {
    const { user } = open('/team?tab=chat', (connection) =>
      failFirstReads(connection, 'teams.goals'),
    );
    expect(
      await screen.findByText('無法讀取這個團隊的目標', {}, { timeout: 4000 }),
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    expect(await screen.findByRole('navigation', { name: '目標' })).toBeInTheDocument();
    expect(screen.queryByText('無法讀取這個團隊的目標')).toBeNull();
  });

  it('draws a long lane in pages and moves to the first card it added', async () => {
    const { user, teams } = open('/team?tab=board');
    await screen.findByRole('region', { name: '測試' });
    for (let index = 0; index < LANE_PAGE + 5; index += 1) {
      teams.addJob(sampleLike(`tq${index}`, { title: `排隊的測試 ${index}` }));
    }
    const lane = screen.getByRole('region', { name: '測試' });
    const more = await within(lane).findByRole('button', { name: '顯示更多（還有 7 個）' });
    expect(within(lane).getAllByRole('listitem')).toHaveLength(LANE_PAGE);
    await user.click(more);
    await waitFor(() => expect(within(lane).getAllByRole('listitem')).toHaveLength(LANE_PAGE + 7));
    expect(within(lane).queryByRole('button', { name: /^顯示更多/ })).toBeNull();
    const added = within(lane).getAllByRole('listitem')[LANE_PAGE];
    expect(added?.querySelector('button')).toHaveFocus();
  });

  it('tells a task’s story from before the feed’s latest page, and as it goes on', async () => {
    const { teams } = open('/team?tab=board&job=tcd02');
    const at = () => new Date().toISOString();
    teams.addActivity(teamIds.app, {
      at: at(),
      job: 'tcd02',
      what: { kind: 'messaged', text: '先別動簽章流程' },
    });
    for (let index = 0; index < 260; index += 1) {
      teams.addActivity(teamIds.app, {
        at: at(),
        job: 'tts01',
        what: { kind: 'started' },
      });
    }
    const history = await screen.findByRole('region', { name: '經過' });
    expect(await within(history).findByText('先別動簽章流程')).toBeInTheDocument();
    teams.addActivity(teamIds.app, {
      at: at(),
      job: 'tcd02',
      what: { kind: 'messaged', text: '簽章可以動了' },
    });
    expect(await within(history).findByText('簽章可以動了')).toBeInTheDocument();
  });

  it('counts the old records that wait for the person’s answer', async () => {
    const { teams } = open('/team?tab=chat');
    await screen.findByRole('navigation', { name: '目標' });
    teams.addJob(
      sampleLike('tlg01', {
        title: '舊的簽章任務',
        state: 'waiting_answer',
        question: {
          id: 'q9',
          to: 'owner',
          kind: 'decision',
          question: '要用哪一張憑證？',
          options: ['開發者 ID', '自簽'],
          askedAt: new Date().toISOString(),
        },
        place: { team: teamIds.app, isLegacy: true },
      }),
    );
    expect(await screen.findByRole('button', { name: '舊紀錄，1 筆等你回答' })).toBeInTheDocument();
  });

  it('closes a goal once it is archived', async () => {
    const { user, router } = open(`/team?tab=chat&goal=${goalIds.scroll}`);
    const panel = await screen.findByRole('region', { name: '監工主對話：桌面版捲動卡頓' });
    await user.click(within(panel).getByRole('button', { name: '目標選項' }));
    await user.click(await screen.findByRole('menuitem', { name: '封存這個目標' }));
    await waitFor(() => expect(router.state.location.search).not.toHaveProperty('goal'));
    const goals = screen.getByRole('navigation', { name: '目標' });
    await waitFor(() => expect(within(goals).queryByText('桌面版捲動卡頓')).toBeNull());
  });

  it('says why a goal can’t start in a team with no 監工 account, rather than seem busy', async () => {
    const { connection } = teamsMock();
    dispose = connection.dispose;
    await connection.client.call('teams.setMembers', {
      team: teamIds.app,
      role: 'lead',
      members: [],
    });
    const { user } = renderWithProviders(<TeamsPage />, {
      path: '/team?tab=chat&goal=new',
      route: '/team',
      connection,
    });
    const box = await screen.findByRole('textbox', { name: '跟監工說新目標' });
    await waitFor(() =>
      expect(box).toHaveAttribute('placeholder', '這個團隊還沒有監工帳號，先在團隊設定加入'),
    );
    await user.type(box, '整理發布流程');
    const start = screen.getByRole('button', { name: '傳送' });
    expect(start).toBeDisabled();
    expect(start).not.toHaveAttribute('data-pending');
    expect(within(start).queryByRole('progressbar')).toBeNull();
  });

  it('says when 監工’s queue is full and keeps the message in the box', async () => {
    const { user } = open(`/team?goal=${goalIds.scroll}`, (connection) => {
      const call = connection.client.call.bind(connection.client);
      connection.client.call = ((name: string, params: { action?: { kind?: string } }) => {
        if (name === 'chat.command' && params.action?.kind === 'send') {
          return Promise.reject(
            new DaemonError({ code: 'busy', message: 'full', params: { reason: 'queueFull' } }),
          );
        }
        return call(name as never, params as never);
      }) as typeof connection.client.call;
    });
    await screen.findByText(/先讓程式設計改成兩張畫面同時傳/);
    const box = screen.getByRole('textbox', { name: '跟監工說話' });
    await user.type(box, '再加一件事{Enter}');
    expect(await screen.findByText('監工的待傳訊息已滿，等它回完再傳')).toBeInTheDocument();
    expect(box).toHaveValue('再加一件事');
  });

  it('maps the team as one centre, its goals whole across a change of 監工', async () => {
    const { teams } = open('/team?tab=map');
    expect(
      await screen.findByRole('region', { name: 'Claude Manager 開發 的任務地圖' }),
    ).toBeInTheDocument();
    // A task handed out by the next 監工 stays on the same map, under the same goal.
    teams.changeJob('tcd03', { leader: ids.research });
    await waitFor(() =>
      expect(screen.getByRole('region', { name: 'Claude Manager 開發 的任務地圖' })).toBeVisible(),
    );
    expect(screen.queryByRole('radio')).toBeNull();
  });

  it('keeps one main landmark and links a member’s tabs to what they show', async () => {
    open(`/team?tab=members&who=account:${ids.research}`);
    const sheet = await screen.findByRole('dialog', { name: 'Research 的即時對話' });
    const tab = within(sheet).getByRole('tab', { name: '即時對話' });
    const panel = within(sheet).getByRole('tabpanel');
    expect(screen.queryAllByRole('main', { hidden: true }).length).toBeLessThanOrEqual(1);
    expect(tab).toHaveAttribute('aria-controls', panel.id);
    expect(panel).toHaveAttribute('aria-labelledby', tab.id);
  });
});
