import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MockConnection } from '@/ipc/mock';
import { goalIds, teamIds } from '@/ipc/mock/teams/samples';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TeamsPage } from './TeamsPage';
import { teamsMock } from './teamsTestKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
  vi.useRealTimers();
});

function open(path: string) {
  const { connection, teams } = teamsMock();
  dispose = connection.dispose;
  const calls = spy(connection);
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams, calls };
}

function spy(connection: MockConnection): unknown[][] {
  const calls: unknown[][] = [];
  const call = connection.client.call.bind(connection.client);
  connection.client.call = ((method: string, params: unknown) => {
    calls.push([method, params]);
    return call(method as never, params as never);
  }) as typeof connection.client.call;
  return calls;
}

const goalPanel = () => screen.findByRole('region', { name: '監工主對話：桌面版捲動卡頓' });

describe('a goal waiting for 監工', () => {
  it('says the server paused the engine, closes the box, and opens again once it is back', async () => {
    const { teams } = open(`/team?goal=${goalIds.scroll}`);
    const panel = await goalPanel();
    act(() => teams.pauseEngine(true));
    expect(await within(panel).findByText('伺服器暫時停用了對話引擎')).toBeInTheDocument();
    expect(within(panel).getByText('伺服器暫停了對話引擎')).toBeInTheDocument();
    const box = within(panel).getByRole('textbox', { name: '跟監工說話' });
    expect(box).toHaveAttribute('placeholder', '伺服器暫停了對話引擎，暫時不能傳訊息');
    expect(box).toBeDisabled();
    const goals = screen.getByRole('navigation', { name: '目標' });
    expect(within(goals).getAllByText(/伺服器暫停中/).length).toBeGreaterThan(0);
    act(() => teams.pauseEngine(false));
    await waitFor(() => expect(within(panel).queryByText('伺服器暫時停用了對話引擎')).toBeNull());
  });

  it('names the folder it could not share, and leads to the folders or tries again', async () => {
    const { teams, user, calls, router } = open(`/team?goal=${goalIds.scroll}`);
    const panel = await goalPanel();
    const refuse = () =>
      act(() => {
        teams.refuseGoalFolder(goalIds.scroll, 'the folder is missing');
      });
    refuse();
    expect(
      await within(panel).findByRole('heading', { name: /^沒辦法把「claude-manager」共用給 / }),
    ).toBeInTheDocument();
    await user.click(within(panel).getByRole('button', { name: '再試一次' }));
    await waitFor(() => expect(calls).toContainEqual(['teams.openGoal', { goal: goalIds.scroll }]));
    refuse();
    await user.click(await within(panel).findByRole('button', { name: '打開專案與資料夾' }));
    // The folders are in the team file now, which opens over the conversation.
    await waitFor(() => expect(router.state.location.search).toMatchObject({ file: 'folders' }));
  });

  it('says its 監工’s Claude Code was not ready, and tries again', async () => {
    const { teams, user, calls } = open(`/team?goal=${goalIds.scroll}`);
    const panel = await goalPanel();
    act(() => {
      teams.claudeNotReady(goalIds.scroll);
    });
    const title = 'Personal 的 Claude Code 沒有準備好';
    expect(await within(panel).findByRole('heading', { name: title })).toBeInTheDocument();
    // The header's line says so too, shorter, beside the goal's state.
    expect(within(panel).getByText('Personal 沒有準備好')).toBeInTheDocument();
    expect(within(panel).getByText('等待中')).toBeInTheDocument();
    expect(within(panel).getByText(/可能卡在資料夾信任的提示/)).toBeInTheDocument();
    // The goal waits in its column's 等待中, saying why.
    const goals = screen.getByRole('navigation', { name: '目標' });
    const waiting = within(goals).getByRole('region', { name: '等待中' });
    expect(within(waiting).getByRole('button', { name: /^桌面版捲動卡頓/ })).toHaveTextContent(
      'Claude Code 沒有準備好',
    );
    await user.click(within(panel).getByRole('button', { name: '再試一次' }));
    await waitFor(() => expect(calls).toContainEqual(['teams.openGoal', { goal: goalIds.scroll }]));
    await waitFor(() => expect(within(panel).queryByRole('heading', { name: title })).toBeNull());
    expect(within(goals).queryByRole('region', { name: '等待中' })).toBeNull();
  });

  it('asks to resume a paused lead when it is the one that comes back first', async () => {
    const { user, calls, connection } = open(`/team?goal=${goalIds.scroll}`);
    const panel = await goalPanel();
    await act(async () => {
      for (const account of [ids.personal, ids.research]) {
        await connection.client.call('teams.holdWorker', {
          worker: { account },
          isHeld: true,
        });
      }
    });
    const resume = await within(panel).findByRole('button', { name: /^恢復 / });
    await user.click(resume);
    await waitFor(() =>
      expect(calls).toContainEqual([
        'teams.holdWorker',
        expect.objectContaining({ isHeld: false }),
      ]),
    );
  });
});

describe('a role whose members are all paused', () => {
  it('says so on its lane and its waiting task, with resume and the role’s settings', async () => {
    const { user, calls, connection, router } = open('/team?tab=board');
    await screen.findByRole('region', { name: '調研' });
    const holdCodex = () =>
      act(async () => {
        await connection.client.call('teams.holdWorker', {
          worker: { agent: 'a1cx' },
          isHeld: true,
        });
      });
    await holdCodex();
    const lane = screen.getByRole('region', { name: '調研' });
    expect(await within(lane).findByText('Codex 已暫停，這個角色的任務先等著')).toBeInTheDocument();
    await user.click(within(lane).getByRole('button', { name: '恢復 Codex' }));
    await waitFor(() =>
      expect(calls).toContainEqual([
        'teams.holdWorker',
        { worker: { agent: 'a1cx' }, isHeld: false },
      ]),
    );
    await waitFor(() => expect(within(lane).queryByText(/Codex 已暫停/)).toBeNull());
    await holdCodex();
    await user.click(await within(lane).findByRole('button', { name: /^比較其他工具的換人策略/ }));
    const notice = await screen.findByText(
      /^Codex 已暫停，不接新任務。恢復 Codex，或在「調研」加入其他成員/,
    );
    const banner = notice.closest('[role="status"]') as HTMLElement;
    expect(within(banner).getByRole('button', { name: '恢復 Codex' })).toBeInTheDocument();
    await user.click(within(banner).getByRole('button', { name: '角色設定' }));
    await waitFor(() =>
      expect(router.state.location.search).toMatchObject({
        tab: 'settings',
        section: 'roles',
        role: 'research',
      }),
    );
  });

  it('is offered no paused member to hand a task to', async () => {
    const { user, connection } = open('/team?tab=board&job=tcd02');
    await screen.findByRole('heading', { name: /./, level: 2 });
    await act(async () => {
      await connection.client.call('teams.holdWorker', {
        worker: { account: ids.research },
        isHeld: true,
      });
    });
    await user.click(await screen.findByRole('button', { name: '換人' }));
    const research = await screen.findByRole('menuitem', { name: /^Research/ });
    expect(research).toHaveAttribute('aria-disabled', 'true');
    expect(research).toHaveTextContent('已暫停');
  });
});

describe('a new goal', () => {
  it('waits for a project folder before it can start', async () => {
    const { connection } = teamsMock();
    dispose = connection.dispose;
    await connection.client.call('teams.update', { team: teamIds.app, folders: [] });
    renderWithProviders(<TeamsPage />, {
      path: '/team?tab=chat&goal=new',
      route: '/team',
      connection,
    });
    const box = await screen.findByRole('textbox', { name: '跟監工說新目標' });
    await waitFor(() =>
      expect(box).toHaveAttribute('placeholder', '這個團隊還沒有專案資料夾，先在團隊設定加入'),
    );
    expect(screen.getByRole('button', { name: '加入專案資料夾' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '傳送' })).toBeDisabled();
  });
});

describe('what the real daemon says that the page words', () => {
  it('says a task whose dependency went away needs the person', async () => {
    const { teams } = open('/team?tab=board');
    const testing = await screen.findByRole('region', { name: '測試' });
    act(() =>
      teams.changeJob('tts02', {
        state: 'queued',
        waiting: { reason: 'dependency_dropped', jobs: ['tgone1'] },
      }),
    );
    expect(
      await within(testing).findByRole('button', { name: /等的任務不會完成 · 需要你處理/ }),
    ).toBeInTheDocument();
  });
});

describe('what the daemon now names', () => {
  it('names the goal’s own folder when the team has several', async () => {
    const { connection, teams } = teamsMock();
    dispose = connection.dispose;
    const [team] = await connection.client.call('teams.list', null);
    const own = team?.folders[0] ?? '';
    await connection.client.call('teams.update', {
      team: teamIds.app,
      folders: [`${own}-docs`, own],
    });
    renderWithProviders(<TeamsPage />, {
      path: `/team?goal=${goalIds.scroll}`,
      route: '/team',
      connection,
    });
    const panel = await goalPanel();
    act(() => {
      teams.refuseGoalFolder(goalIds.scroll, 'the folder is missing');
    });
    expect(
      await within(panel).findByRole('heading', { name: /^沒辦法把「claude-manager」共用給 / }),
    ).toBeInTheDocument();
    expect(within(panel).getByText(own)).toBeInTheDocument();
  });

  it('says which 監工 handed tasks out, in the feed and in a task’s story', async () => {
    // At noon the sample's hand-out, under two hours before, was today: only its time of day.
    const noon = new Date();
    noon.setHours(12, 0, 0, 0);
    vi.useFakeTimers({ toFake: ['Date'], shouldAdvanceTime: true });
    vi.setSystemTime(noon);
    open('/team?tab=board&job=trs02');
    const history = await screen.findByRole('region', { name: '經過' });
    expect(await within(history).findByText(/^Work 派給/)).toBeInTheDocument();
    expect(screen.getByText(/Work \d{2}:\d{2} 派出/)).toBeInTheDocument();
  });

  it('shows the goals an account leads in its live view', async () => {
    const { connection } = teamsMock();
    dispose = connection.dispose;
    // Personal's one running task, from before teams, would come first otherwise.
    await connection.client.call('team.cancel', { job: 't7k2a' });
    renderWithProviders(<TeamsPage />, {
      path: `/team?who=account:${ids.personal}`,
      route: '/team',
      connection,
    });
    // Personal runs the two goals that are under way; the daemon lists both (`leading`).
    const sheet = await screen.findByRole('dialog', { name: 'Personal 的即時對話' });
    expect(await within(sheet).findByText('主持 2 個目標')).toBeInTheDocument();
    expect(
      await within(sheet).findByRole('tab', { name: /把協作改成角色團隊/ }),
    ).toBeInTheDocument();
    expect(within(sheet).getByRole('tab', { name: /桌面版捲動卡頓/ })).toBeInTheDocument();
  });
});
