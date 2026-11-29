import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MockConnection } from '@/ipc/mock';
import { teamIds } from '@/ipc/mock/teams/samples';
import type { Team } from '@/ipc/types';
import { openTeamFile } from './teamFileTestKit';

const part = () => screen.getByRole('region', { name: '調度' });
const sentence = (start: string) =>
  within(part()).getByText((_, element) =>
    Boolean(element?.tagName === 'P' && element.textContent?.startsWith(start)),
  );

/** A daemon from before dispatch: its teams say nothing of how work is routed. */
async function olderDaemon(connection: MockConnection) {
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    const answer = await call(method as never, params as never);
    if (method !== 'teams.list') return answer;
    return (answer as Team[]).map(({ dispatch: _, ...team }) => team);
  }) as typeof connection.client.call;
}

describe('調度, as sentences', () => {
  it('says how members are picked, each choice in its own words', async () => {
    const view = await openTeamFile();
    expect(sentence('挑成員時')).toHaveTextContent(
      '挑成員時兼顧成本與品質，小事交給便宜的 AI，大事交給最強的。',
    );
    expect(sentence('沒有合適的角色時')).toHaveTextContent(
      '沒有合適的角色時，允許向其他角色借調有空、擅長這件事的成員。',
    );
    expect(sentence('監工')).toHaveTextContent('監工可以自己做 10 分鐘 內、低風險的小事');
    expect(sentence('中高風險或大型的')).toHaveTextContent('下一版起生效');
    expect(sentence('團隊同時')).toHaveTextContent('團隊同時進行的任務數不限');
    expect(sentence('絕不派給')).toHaveTextContent(/固定$/);
    view.unmount();
  });

  it('changes the policy from its blue words, a cap and back to none', async () => {
    const view = await openTeamFile();
    await view.user.click(within(part()).getByRole('button', { name: '挑成員時：兼顧成本與品質' }));
    await view.user.click(await screen.findByRole('menuitemradio', { name: '省錢優先' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setDispatchPolicy', {
        team: teamIds.app,
        cost: 'saving',
      }),
    );
    expect(await within(part()).findByText(/能用便宜的 AI 就不用貴的/)).toBeInTheDocument();
    await view.user.click(within(part()).getByRole('button', { name: '團隊同時進行的任務：不限' }));
    await view.user.click(await screen.findByRole('menuitemradio', { name: '4 個' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setDispatchPolicy', {
        team: teamIds.app,
        maxRunning: 4,
      }),
    );
    expect(await within(part()).findByText(/其餘排隊等候/)).toBeInTheDocument();
    await view.user.click(within(part()).getByRole('button', { name: '團隊同時進行的任務：4 個' }));
    await view.user.click(await screen.findByRole('menuitemradio', { name: '不限' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setDispatchPolicy', {
        team: teamIds.app,
        maxRunning: 0,
      }),
    );
    await view.user.click(within(part()).getByRole('button', { name: '監工自己做小事：可以' }));
    await view.user.click(await screen.findByRole('menuitemradio', { name: '不要' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setDispatchPolicy', {
        team: teamIds.app,
        leadDoesSmall: false,
      }),
    );
    expect(await within(part()).findByText(/每件工作都派給成員/)).toBeInTheDocument();
    view.unmount();
  });

  it('shows an older daemon’s team the defaults, which cannot be changed yet', async () => {
    const view = await openTeamFile({ prepare: olderDaemon });
    expect(within(part()).getByText(/背景服務還沒更新/)).toBeInTheDocument();
    expect(sentence('挑成員時')).toHaveTextContent('兼顧成本與品質');
    expect(within(part()).getByRole('button', { name: '挑成員時：兼顧成本與品質' })).toBeDisabled();
    view.unmount();
  });
});

describe('調度’s budgets', () => {
  it('say there is none at first, and set the day’s hours from a common number', async () => {
    const view = await openTeamFile();
    expect(sentence('每天讓任務工作的時數')).toHaveTextContent(
      '每天讓任務工作的時數不限（從午夜算起）。',
    );
    expect(sentence('每個目標派出的任務數')).toHaveTextContent('每個目標派出的任務數不限。');
    await view.user.click(within(part()).getByRole('button', { name: '每天的任務工作時數：不限' }));
    await view.user.click(await screen.findByRole('menuitemradio', { name: '8 小時' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setDispatchPolicy', {
        team: teamIds.app,
        dailyRunHours: 8,
      }),
    );
    expect(await within(part()).findByText(/用完就等到午夜/)).toHaveTextContent(
      '每天最多讓任務工作 8 小時（從午夜算起，同時跑的任務各算各的），用完就等到午夜。',
    );
    await view.user.click(within(part()).getByRole('button', { name: '每個目標的任務數：不限' }));
    await view.user.click(await screen.findByRole('menuitemradio', { name: '40 個' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setDispatchPolicy', {
        team: teamIds.app,
        goalMaxTasks: 40,
      }),
    );
    expect(await within(part()).findByText(/監工要再多派時會先問你/)).toBeInTheDocument();
    await view.user.click(
      within(part()).getByRole('button', { name: '每天的任務工作時數：8 小時' }),
    );
    await view.user.click(await screen.findByRole('menuitemradio', { name: '不限' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setDispatchPolicy', {
        team: teamIds.app,
        dailyRunHours: 0,
      }),
    );
    view.unmount();
  });

  it('take any number typed in, and say under the sentence when it is out of range', async () => {
    const view = await openTeamFile();
    await view.user.click(within(part()).getByRole('button', { name: '每天的任務工作時數：不限' }));
    await view.user.click(await screen.findByRole('menuitemradio', { name: '其他…' }));
    const box = await within(part()).findByRole('textbox', {
      name: '每天的任務工作時數，輸入數字，0 表示不限',
    });
    expect(box).toHaveFocus();
    await view.user.type(box, '幾個{Enter}');
    expect(await within(part()).findByRole('alert')).toHaveTextContent('請輸入整數，0 表示不限。');
    await view.user.clear(box);
    await view.user.type(box, '1500{Enter}');
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setDispatchPolicy', {
        team: teamIds.app,
        dailyRunHours: 1500,
      }),
    );
    expect(await within(part()).findByRole('alert')).toHaveTextContent(
      '每天最多可以設 1,000 小時。',
    );
    // Another number clears it.
    await view.user.click(within(part()).getByRole('button', { name: '每天的任務工作時數：不限' }));
    await view.user.click(await screen.findByRole('menuitemradio', { name: '12 小時' }));
    await waitFor(() => expect(within(part()).queryByRole('alert')).toBeNull());
    view.unmount();
  });

  it('leave a typed box as it was on Escape', async () => {
    const view = await openTeamFile();
    await view.user.click(within(part()).getByRole('button', { name: '每個目標的任務數：不限' }));
    await view.user.click(await screen.findByRole('menuitemradio', { name: '其他…' }));
    const box = await within(part()).findByRole('textbox');
    await view.user.type(box, '25{Escape}');
    expect(within(part()).queryByRole('textbox')).toBeNull();
    expect(view.call).not.toHaveBeenCalledWith(
      'teams.setDispatchPolicy',
      expect.objectContaining({ goalMaxTasks: 25 }),
    );
    expect(screen.getByRole('dialog', { name: '團隊檔案' })).toBeInTheDocument();
    view.unmount();
  });

  it('are not offered by a daemon that keeps no budgets', async () => {
    const view = await openTeamFile({
      prepare: async (connection) => {
        const call = connection.client.call.bind(connection.client);
        connection.client.call = (async (method: string, params: unknown) => {
          if (method === 'teams.goalMatrices') {
            throw new DaemonError(apiError('invalid_request', 'unknown method'));
          }
          return call(method as never, params as never);
        }) as typeof connection.client.call;
      },
    });
    expect(sentence('團隊同時')).toBeInTheDocument();
    await waitFor(() => expect(within(part()).queryByText(/每天讓任務工作的時數/)).toBeNull());
    view.unmount();
  });
});
