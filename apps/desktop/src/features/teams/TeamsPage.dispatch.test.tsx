import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { dispatchIds } from '@/ipc/mock/teams/dispatchSamples';
import { goalIds, teamIds } from '@/ipc/mock/teams/samples';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TeamsPage } from './TeamsPage';
import { teamsMock } from './teamsTestKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

/** The page on the mock with dispatch's samples: kinds, cards, a borrowed and a parked task. */
function open(path: string) {
  const { connection, teams } = teamsMock();
  teams.seedDispatchSamples();
  dispose = connection.dispose;
  const call = vi.spyOn(connection.client, 'call');
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams, call };
}

describe('the board with dispatch', () => {
  it('puts tasks waiting on a role the team lacks in 待安排, before the lanes', async () => {
    open(`/team?team=${teamIds.clientA}&tab=tasks`);
    const parked = await screen.findByRole('region', { name: '待安排的任務' });
    expect(within(parked).getByText('這些任務在等的角色還沒建立')).toBeInTheDocument();
    expect(
      within(parked).getByRole('button', { name: /^整理對外 API 文件，等你決定，等你處理建議卡/ }),
    ).toBeInTheDocument();
    const lanes = screen.getAllByRole('region');
    expect(lanes[0]).toBe(parked);
  });

  it('says when an emptied role moves a task, and marks a borrowed one', async () => {
    open(`/team?team=${teamIds.app}&tab=tasks`);
    const product = await screen.findByRole('region', { name: '產品規劃' });
    expect(
      within(product).getByText(/^角色裡沒有能接它的成員，\d\d:\d\d 改派$/),
    ).toBeInTheDocument();
    const research = screen.getByRole('region', { name: '調研' });
    expect(within(research).getByText('借調自調研')).toBeInTheDocument();
  });
});

describe('a task’s placement', () => {
  it('says why it went where it did and which step put it there', async () => {
    open(`/team?team=${teamIds.app}&tab=tasks&job=${dispatchIds.measured}`);
    const block = await screen.findByRole('region', { name: '安排' });
    expect(block).toHaveTextContent('效能 · Research 擅長，額度剩 60%，成本剛好');
    expect(block).toHaveTextContent('負責這類工作的角色 · 效能 · 中型任務 · 預估 45 分鐘');
    expect(block).toHaveTextContent('沒有釘選：照順序與額度換人');
  });

  it('carries the card a waiting task is on, and applies it from there', async () => {
    const view = open(`/team?team=${teamIds.clientA}&tab=tasks&job=${dispatchIds.parked}`);
    const block = await screen.findByRole('region', { name: '安排' });
    const card = await within(block).findByRole('region', { name: '沒有人能接「文件」的工作' });
    expect(card).toHaveTextContent(
      '團隊少了「文件撰寫」這個角色。加回來並讓 Research 加入，這些任務就能開始。',
    );
    await view.user.click(within(card).getByRole('button', { name: '加回角色' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.actOnSuggestion', {
        suggestion: dispatchIds.parkedCard,
        apply: true,
      }),
    );
    // The role is back with Research in it, and the task waits there for its turn.
    await waitFor(() => expect(block).toHaveTextContent('文件 · 等待安排'));
    expect(block).toHaveTextContent('負責這類工作的角色');
    expect(within(block).queryByRole('button', { name: '加回角色' })).toBeNull();
  });

  it('moves a waiting task to another role and pins it to a member', async () => {
    const view = open(`/team?team=${teamIds.app}&tab=tasks&job=tdsp5`);
    const block = await screen.findByRole('region', { name: '安排' });
    await view.user.click(within(block).getByRole('button', { name: '安排' }));
    const menu = await screen.findByRole('menu');
    expect(within(menu).getByRole('menuitem', { name: /架構設計/ })).toHaveAttribute(
      'aria-disabled',
      'true',
    );
    await view.user.click(within(menu).getByRole('menuitem', { name: /^調研/ }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.placeTask', {
        job: 'tdsp5',
        role: 'research',
        pin: false,
      }),
    );
    expect(await within(block).findByText('你安排的')).toBeInTheDocument();
    // Codex runs its one task of the role: it can be pinned, not handed the task now.
    await view.user.click(within(block).getByRole('button', { name: '安排' }));
    const busy = await screen.findByRole('menu');
    expect(within(busy).getByRole('menuitem', { name: /^Codex/ })).toHaveAttribute(
      'aria-disabled',
      'true',
    );
    await view.user.click(within(busy).getByRole('menuitem', { name: /^UI 設計/ }));
    await view.user.click(within(block).getByRole('button', { name: '安排' }));
    const again = await screen.findByRole('menu');
    await view.user.click(within(again).getByRole('menuitem', { name: /^Personal/ }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.placeTask', {
        job: 'tdsp5',
        worker: { account: ids.personal },
        pin: false,
      }),
    );
    await view.user.click(await within(block).findByRole('button', { name: '只讓 Personal 做' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.placeTask', {
        job: 'tdsp5',
        worker: { account: ids.personal },
        pin: true,
      }),
    );
    expect(await within(block).findByText('已釘選：只有 Personal 能做')).toBeInTheDocument();
  });
});

describe('where a task came from', () => {
  it('says the role named was empty, and nothing of it once the person placed the task', async () => {
    const { connection, teams } = teamsMock();
    teams.seedDispatchSamples();
    dispose = connection.dispose;
    const [made] = await connection.client.call('teams.createTasks', {
      team: teamIds.app,
      folder: '/Users/me/Developer/claude-manager',
      tasks: [{ title: '寫需求', task: '…', role: 'product', work: { kind: 'planning' } }],
    });
    const job = made?.id ?? '';
    const view = renderWithProviders(<TeamsPage />, {
      path: `/team?team=${teamIds.app}&tab=tasks&job=${job}`,
      route: '/team',
      connection,
    });
    const block = await screen.findByRole('region', { name: '安排' });
    expect(block).toHaveTextContent('原本指名「產品規劃」，那裡沒有能接的成員');
    await connection.client.call('teams.placeTask', { job, role: 'coding', pin: false });
    await waitFor(() => expect(block).toHaveTextContent('你安排的'));
    expect(block).not.toHaveTextContent('原本');
    view.unmount();
  });
});

describe('suggestion cards in the conversation', () => {
  it('sit where they were made and fold into a quiet line once put aside', async () => {
    const view = open(`/team?team=${teamIds.app}&goal=${goalIds.scroll}`);
    const card = await screen.findByRole('region', { name: '「資安審查」沒有人能接這些任務' });
    expect(card).toHaveTextContent('把 Personal 加進「資安審查」，這些任務就能開始。');
    expect(within(card).getByRole('button', { name: '畫面傳輸的權限與輸入檢查' })).toBeVisible();
    await view.user.click(within(card).getByRole('button', { name: '先不要' }));
    expect(
      await screen.findByText(/^先不要：把 Personal 加進「資安審查」，任務繼續等 · /),
    ).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: '「資安審查」沒有人能接這些任務' })).toBeNull();
  });

  it('shows the cards decided earlier as lines', async () => {
    open(`/team?team=${teamIds.app}&goal=${goalIds.roles}`);
    expect(await screen.findByText(/^已採用：允許借調 · /)).toBeInTheDocument();
  });

  it('stops asking about a card once it is put aside, in the task’s history too', async () => {
    const view = open(`/team?team=${teamIds.app}&tab=tasks&job=${dispatchIds.security}`);
    const history = await screen.findByRole('region', { name: '經過' });
    expect(await within(history).findByText('等你處理建議卡')).toBeInTheDocument();
    await view.connection.client.call('teams.actOnSuggestion', {
      suggestion: dispatchIds.card,
      apply: false,
    });
    expect(await within(history).findByText('先不要，任務繼續等')).toBeInTheDocument();
    expect(within(history).queryByText('等你處理建議卡')).toBeNull();
  });

  it('brings the card into view from the task waiting on it', async () => {
    const view = open(`/team?team=${teamIds.app}&tab=tasks&job=${dispatchIds.security}`);
    const block = await screen.findByRole('region', { name: '安排' });
    await view.user.click(await within(block).findByRole('button', { name: '在對話裡看' }));
    const heading = await screen.findByRole(
      'heading',
      { name: '「資安審查」沒有人能接這些任務' },
      { timeout: 3000 },
    );
    await waitFor(() => expect(heading).toHaveFocus(), { timeout: 3000 });
  });
});
