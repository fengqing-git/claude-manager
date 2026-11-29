import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { goalIds, teamIds } from '@/ipc/mock/teams/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { placeOf, rememberPlace } from '../placeMemory';
import { TeamsPage } from '../TeamsPage';
import { teamsMock } from '../teamsTestKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
  vi.useRealTimers();
  localStorage.removeItem('cm:teams-place');
});

function open(path = '/team') {
  const { connection, teams } = teamsMock();
  dispose = connection.dispose;
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams };
}

const goalsColumn = () => screen.findByRole('navigation', { name: '目標' });

describe('the goals column', () => {
  it('groups the goals and reads each one’s progress out', async () => {
    open();
    const column = await goalsColumn();
    const running = await within(column).findByRole('region', { name: '進行中' });
    const titles = ['把協作改成角色團隊', '桌面版捲動卡頓', 'Windows 安裝程式簽章'];
    const goals = within(running).getAllByRole('button');
    expect(goals).toHaveLength(3);
    for (const [index, goal] of goals.entries()) {
      expect(goal).toHaveAccessibleName(new RegExp(`^${titles[index]}`));
    }
    const roles = within(running).getByRole('button', { name: /^把協作改成角色團隊/ });
    expect(roles).toHaveTextContent('Personal 主持');
    expect(roles).toHaveTextContent('2 個進行中');
    expect(
      within(roles).getByRole('img', { name: '7 個任務：2 個進行中、2 個等待、3 個排隊' }),
    ).toBeInTheDocument();
    const done = within(column).getByRole('region', { name: '已完成' });
    const release = within(done).getByRole('button', { name: /^0\.1\.47 發布前檢查/ });
    // A finished goal is only its title and when.
    expect(within(release).queryByRole('img')).toBeNull();
    expect(within(column).queryByRole('region', { name: '等待中' })).toBeNull();
  });

  it('moves a goal whose open tasks all wait to 等待中, saying for whom', async () => {
    // At noon a rest that ends in half an hour ends today, so it says only the time of day.
    const noon = new Date();
    noon.setHours(12, 0, 0, 0);
    vi.useFakeTimers({ toFake: ['Date'], shouldAdvanceTime: true });
    vi.setSystemTime(noon);
    const { teams } = open();
    const column = await goalsColumn();
    await within(column).findByRole('region', { name: '進行中' });
    const until = new Date(Date.now() + 30 * 60_000).toISOString();
    act(() => {
      teams.changeJob('tcd03', { state: 'done' });
      teams.changeJob('tts01', {
        state: 'queued',
        waiting: { reason: 'worker_resting', rest: 'quota', window: 'five_hour', until },
      });
    });
    const waiting = await within(column).findByRole('region', { name: '等待中' });
    const scroll = within(waiting).getByRole('button', { name: /^桌面版捲動卡頓/ });
    expect(scroll).toHaveTextContent(/等測試成員恢復 · \d{2}:\d{2}/);
    expect(
      within(scroll).getByRole('img', { name: '2 個任務：1 個完成、1 個等待' }),
    ).toBeInTheDocument();
  });
});

describe('the goal that opens', () => {
  const panel = (title: string) => screen.findByRole('region', { name: `監工主對話：${title}` });

  it('opens the goal last shown on the team when the address names none', async () => {
    rememberPlace(teamIds.app, { goal: goalIds.scroll });
    open('/team');
    expect(await panel('桌面版捲動卡頓')).toBeInTheDocument();
  });

  it('remembers each goal shown, and opens the first one when the remembered goal is gone', async () => {
    const first = open(`/team?goal=${goalIds.scroll}`);
    await panel('桌面版捲動卡頓');
    await waitFor(() => expect(placeOf(teamIds.app)?.goal).toBe(goalIds.scroll));
    first.unmount();
    dispose?.();
    rememberPlace(teamIds.app, { goal: 'o9gone' });
    open('/team');
    expect(await panel('把協作改成角色團隊')).toBeInTheDocument();
  });

  it('does not remember a new goal’s box as the place to come back to', async () => {
    rememberPlace(teamIds.app, { goal: goalIds.scroll });
    open('/team?goal=new');
    await screen.findByRole('textbox', { name: '跟監工說新目標' });
    expect(placeOf(teamIds.app)?.goal).toBe(goalIds.scroll);
  });

  it('puts the keyboard in a new goal’s box when one is asked for', async () => {
    const { user } = open(`/team?goal=${goalIds.roles}`);
    const column = await goalsColumn();
    await user.click(within(column).getByRole('button', { name: '新目標' }));
    const box = await screen.findByRole('textbox', { name: '跟監工說新目標' });
    await waitFor(() => expect(box).toHaveFocus());
  });
});

describe('the goals column from the keyboard', () => {
  it('comes in on the open goal and walks the column with the arrow keys', async () => {
    const { user, router } = open(`/team?goal=${goalIds.scroll}`);
    const column = await goalsColumn();
    const roles = await within(column).findByRole('button', { name: /^把協作改成角色團隊/ });
    const scroll = within(column).getByRole('button', { name: /^桌面版捲動卡頓/ });
    const signing = within(column).getByRole('button', { name: /^Windows 安裝程式簽章/ });
    const release = within(column).getByRole('button', { name: /^0\.1\.47 發布前檢查/ });
    // Tab comes in on the open goal only.
    expect(scroll).toHaveAttribute('tabindex', '0');
    expect(roles).toHaveAttribute('tabindex', '-1');
    scroll.focus();
    await user.keyboard('{ArrowDown}');
    expect(signing).toHaveFocus();
    await user.keyboard('{ArrowUp}{ArrowUp}');
    expect(roles).toHaveFocus();
    await user.keyboard('{End}');
    expect(release).toHaveFocus();
    await user.keyboard('{Home}');
    expect(roles).toHaveFocus();
    // Moving the focus opens nothing; Return opens the goal it is on.
    expect(router.state.location.search).toMatchObject({ goal: goalIds.scroll });
    await user.keyboard('{ArrowDown}{ArrowDown}{Enter}');
    await waitFor(() =>
      expect(router.state.location.search).toMatchObject({ goal: goalIds.signing }),
    );
  });
});

describe('the conversation’s head and rows', () => {
  it('says the goal’s state and folder, and the folder opens the team file', async () => {
    const { user, router } = open(`/team?goal=${goalIds.roles}`);
    const panel = await screen.findByRole('region', { name: '監工主對話：把協作改成角色團隊' });
    const title = within(panel).getByRole('heading', { name: '把協作改成角色團隊' });
    expect(within(title.parentElement as HTMLElement).getByText('進行中')).toBeInTheDocument();
    await user.click(
      within(panel).getByRole('button', { name: '資料夾 claude-manager，在團隊檔案打開' }),
    );
    await waitFor(() => expect(router.state.location.search).toMatchObject({ file: 'folders' }));
  });

  it('heads 監工’s answers with who answers, and again after 監工 changed', async () => {
    open(`/team?goal=${goalIds.roles}`);
    const log = await screen.findByRole('log', { name: '跟監工的對話：把協作改成角色團隊' });
    expect(await within(log).findByText('Work · Opus 5.5')).toBeInTheDocument();
    expect(within(log).getByText('Personal · Opus 5.5')).toBeInTheDocument();
    expect(within(log).getAllByText('監工')).toHaveLength(2);
    // The person's words, with when they said them.
    const said = within(log).getByText(/^把協作改成角色團隊：先調研現有做法/);
    expect(said.parentElement).toHaveTextContent(/\d{2}:\d{2}$/);
  });

  it('opens a member’s live view from its face in the plan', async () => {
    const { user, router } = open(`/team?goal=${goalIds.roles}`);
    const plan = await screen.findByRole('region', { name: '派工計畫' });
    await user.click(within(plan).getByRole('button', { name: '看 Codex 的即時對話' }));
    await waitFor(() => expect(router.state.location.search).toMatchObject({ who: 'agent:a1cx' }));
  });
});
