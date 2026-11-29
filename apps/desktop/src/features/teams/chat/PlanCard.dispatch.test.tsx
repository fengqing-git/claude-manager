import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { ToolItem } from '@/features/claudeChat/chatModel';
import { dispatchIds, dispatchPlan } from '@/ipc/mock/teams/dispatchSamples';
import { sampleTeams, teamIds } from '@/ipc/mock/teams/samples';
import type { Team } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { teamsMock } from '../teamsTestKit';
import { PlanCard } from './PlanCard';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

const team = sampleTeams(Date.now()).find((one) => one.id === teamIds.app) as Team;

/** 監工's call with kinds, as the dispatch samples hold it, in a state of our choosing. */
function planTool(patch: Partial<ToolItem> = {}): ToolItem {
  const body = dispatchPlan();
  if (body.kind !== 'tool') throw new Error('not a tool call');
  return {
    kind: 'tool',
    id: 'toolu_plan_dispatch',
    tool: body.name,
    input: body.input,
    output: body.output ?? '',
    state: 'done',
    ...patch,
  };
}

function render(tool: ToolItem) {
  const { connection, teams } = teamsMock();
  teams.seedDispatchSamples();
  dispose = connection.dispose;
  return { ...renderWithProviders(<PlanCard tool={tool} team={team} />, { connection }), teams };
}

const row = (title: string) =>
  screen.getAllByRole('listitem').find((item) => item.textContent?.includes(title)) as HTMLElement;

describe('a plan handed out by kind', () => {
  it('reads "#n" as the batch’s n-th task, and says 監工 does its part after it', async () => {
    render(planTool());
    await screen.findByRole('region', { name: '派工計畫' });
    // Waits for the first task, borrowed from 調研, before 監工 does it.
    await waitFor(() =>
      expect(row('更新捲動效能的說明')).toHaveTextContent('等調研完成後監工自己做'),
    );
    expect(row('審查畫面傳輸的改動')).toHaveTextContent('測試 · 等調研完成');
  });

  it('stops asking once the card is put aside', async () => {
    const view = render(planTool());
    await screen.findByRole('region', { name: '派工計畫' });
    await waitFor(() => expect(row('畫面傳輸的權限與輸入檢查')).toHaveTextContent('等你決定'));
    await view.connection.client.call('teams.actOnSuggestion', {
      suggestion: dispatchIds.card,
      apply: false,
    });
    await waitFor(() =>
      expect(row('畫面傳輸的權限與輸入檢查')).toHaveTextContent('你先前沒有採用，任務繼續等'),
    );
    expect(within(row('畫面傳輸的權限與輸入檢查')).queryByText('等你決定')).toBeNull();
    expect(screen.getByRole('region', { name: '派工計畫' })).toHaveTextContent(/1 排隊|2 排隊/);
  });

  it('says a refused call handed nothing out, and why', async () => {
    render(
      planTool({
        state: 'error',
        output:
          'task #3 depends on #2, which you should do yourself: do #2 first, then hand out #3',
      }),
    );
    const plan = await screen.findByRole('region', { name: '派工計畫' });
    expect(plan).toHaveTextContent('沒有派出');
    expect(plan).not.toHaveTextContent('派工中');
    expect(plan).toHaveTextContent('有一項要監工先自己做完，其他任務才能派出；監工會調整後再派。');
    expect(within(plan).getAllByText('沒有派出').length).toBeGreaterThan(1);
  });
});
