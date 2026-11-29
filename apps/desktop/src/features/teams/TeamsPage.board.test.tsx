import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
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
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams };
}

describe('the board', () => {
  it('has a lane for each role at work with its members’ places and its tasks', async () => {
    open('/team?tab=board');
    const coding = await screen.findByRole('region', { name: '程式設計' });
    expect(within(coding).getByText('3 個任務')).toBeInTheDocument();
    expect(within(coding).getByText(/名額/)).toBeInTheDocument();
    expect(
      within(coding).getByRole('button', {
        name: /^依角色派工與換人續接，續接中，Research · 第 3／5 步/,
      }),
    ).toBeInTheDocument();
    for (const role of ['調研', 'UI 設計', '測試', '運維']) {
      expect(screen.getByRole('region', { name: role })).toBeInTheDocument();
    }
    // 監工 runs main conversations, not tasks.
    expect(screen.queryByRole('region', { name: '監工' })).toBeNull();
  });

  it('follows a task as it changes', async () => {
    const { teams } = open('/team?tab=board');
    const testing = await screen.findByRole('region', { name: '測試' });
    expect(within(testing).getByText('桌面版捲動回歸測試')).toBeInTheDocument();
    teams.changeJob('tts01', { state: 'review', summary: '寫好了' });
    await waitFor(() =>
      expect(
        within(testing).getByRole('button', { name: /^桌面版捲動回歸測試，待驗收/ }),
      ).toBeInTheDocument(),
    );
  });

  it('shows the roles that have members but no tasks on request', async () => {
    const { user } = open('/team?tab=board');
    const quiet = await screen.findByRole('button', { name: '另 1 個角色：驗收' });
    expect(screen.queryByRole('region', { name: '驗收' })).toBeNull();
    await user.click(quiet);
    expect(await screen.findByRole('region', { name: '驗收' })).toBeInTheDocument();
    expect(quiet).toHaveAttribute('aria-pressed', 'true');
  });
});

describe('a task’s detail', () => {
  it('shows who worked on it, why it changed hands, who is next and its handoff pack', async () => {
    open('/team?tab=board&job=tcd01');
    expect(
      await screen.findByRole('heading', { name: '依角色派工與換人續接', level: 2 }),
    ).toBeInTheDocument();
    const executors = await screen.findByRole('region', { name: '執行者' });
    expect(within(executors).getByText('Client A')).toBeInTheDocument();
    expect(within(executors).getByText('Research')).toBeInTheDocument();
    expect(within(executors).getByText('7 天額度用完')).toBeInTheDocument();
    expect(within(executors).getByText('交接包＋原對話 · 0.8 秒接上')).toBeInTheDocument();
    expect(screen.getByText('下一位備援：Claude Code（本機）')).toBeInTheDocument();
    const pack = screen.getByRole('region', { name: '交接包' });
    expect(within(pack).getByText('換人時帶交接包續接')).toBeInTheDocument();
    expect(within(pack).getByText('crates/cm-daemon/src/team/handover.rs')).toBeInTheDocument();
    const history = screen.getByRole('region', { name: '經過' });
    expect(within(history).getByText('Client A 7 天額度用完')).toBeInTheDocument();
  });

  it('hands a waiting task to another member of its role, and not one that runs', async () => {
    const running = open('/team?tab=board&job=tcd01');
    await screen.findByRole('heading', { name: '依角色派工與換人續接', level: 2 });
    expect(screen.queryByRole('button', { name: '換人' })).toBeNull();
    running.unmount();
    dispose?.();
    const { user } = open('/team?tab=board&job=tcd02');
    await user.click(await screen.findByRole('button', { name: '換人' }));
    await user.click(await screen.findByRole('menuitem', { name: 'Research' }));
    // The task is Research's now: the detail reads again who works on it.
    const executors = await screen.findByRole('region', { name: '執行者' });
    await waitFor(() => expect(within(executors).getByText('Research')).toBeInTheDocument());
    expect(within(executors).queryByText('Work')).toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();
  });
});
