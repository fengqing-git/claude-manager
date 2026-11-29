import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { teamIds } from '@/ipc/mock/teams/samples';
import { openTeamFile } from './teamFileTestKit';

const rules = () => screen.getByRole('region', { name: '換人' });

describe('換人, as sentences', () => {
  it('sets the 5-hour rule from its blue words, the sentence saying what happens', async () => {
    const view = await openTeamFile();
    const pick = within(rules()).getByRole('button', { name: '用完 5 小時額度時：等它恢復' });
    expect(rules()).toHaveTextContent('原本的對話接著用，最省額度。');
    await view.user.click(pick);
    await view.user.click(await screen.findByRole('menuitemradio', { name: '立刻交給下一位' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.update', {
        team: teamIds.app,
        rules: { fiveHourSwitches: true, failuresSwitch: true, failuresBeforeSwitch: 3 },
      }),
    );
    expect(
      await within(rules()).findByRole('button', { name: '用完 5 小時額度時：立刻交給下一位' }),
    ).toBeVisible();
    expect(rules()).toHaveTextContent('帶著交接包從斷點接著做。');
    view.unmount();
  });

  it('sets how many failures hand a task over, and turns that off', async () => {
    const view = await openTeamFile();
    await view.user.click(
      within(rules()).getByRole('button', { name: '連續失敗幾次就換人：3 次' }),
    );
    await view.user.click(await screen.findByRole('menuitemradio', { name: '5 次' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.update', {
        team: teamIds.app,
        rules: expect.objectContaining({ failuresBeforeSwitch: 5 }),
      }),
    );
    await view.user.click(within(rules()).getByRole('button', { name: '連續失敗時：交給下一位' }));
    await view.user.click(await screen.findByRole('menuitemradio', { name: '留在原成員重試' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.update', {
        team: teamIds.app,
        rules: { fiveHourSwitches: false, failuresSwitch: false, failuresBeforeSwitch: 5 },
      }),
    );
    // Without switching, the count has nothing to set.
    await waitFor(() =>
      expect(within(rules()).queryByRole('button', { name: /^連續失敗幾次就換人/ })).toBeNull(),
    );
    expect(rules()).toHaveTextContent('重試用完任務才算失敗。');
    view.unmount();
  });

  it('keeps a change made while another is on its way, each built on the one before', async () => {
    const view = await openTeamFile();
    let land: () => void = () => undefined;
    let isFirst = true;
    view.call.mockImplementation((async (method: string, params: never) => {
      if (method === 'teams.update' && isFirst) {
        isFirst = false;
        await new Promise<void>((resolve) => (land = resolve));
      }
      return view.original(method as never, params);
    }) as never);
    await view.user.click(
      within(rules()).getByRole('button', { name: '用完 5 小時額度時：等它恢復' }),
    );
    await view.user.click(await screen.findByRole('menuitemradio', { name: '立刻交給下一位' }));
    await view.user.click(
      within(rules()).getByRole('button', { name: '連續失敗幾次就換人：3 次' }),
    );
    await view.user.click(await screen.findByRole('menuitemradio', { name: '4 次' }));
    land();
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.update', {
        team: teamIds.app,
        rules: { fiveHourSwitches: true, failuresSwitch: true, failuresBeforeSwitch: 4 },
      }),
    );
    expect(view.call.mock.calls.filter(([method]) => method === 'teams.update')).toHaveLength(2);
    view.unmount();
  });

  it('says quietly what is always so', async () => {
    const view = await openTeamFile();
    for (const words of [
      '成員用完本週額度時，立刻交給下一位',
      '額度快用完時（5 小時用到 90%、本週用到 95%）',
      '登入失效或帳號停用時',
      '成員被暫停時',
      '監工用完任何額度時',
      '同一個角色暫時沒人能接時就排隊',
    ]) {
      const sentence = within(rules()).getByText((_, element) =>
        Boolean(element?.tagName === 'P' && element.textContent?.startsWith(words)),
      );
      expect(sentence).toHaveTextContent(/固定$/);
    }
    view.unmount();
  });

  it('names the roles with their own rules and puts one back on the team’s', async () => {
    const view = await openTeamFile();
    expect(within(rules()).getByText('這些角色另外設定')).toBeVisible();
    expect(within(rules()).getByRole('button', { name: '運維' })).toBeVisible();
    expect(rules()).toHaveTextContent('運維：5 小時額度用完也換人');
    await view.user.click(within(rules()).getByRole('button', { name: '改回跟團隊' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith(
        'teams.updateRole',
        expect.objectContaining({ role: 'operations', rules: {} }),
      ),
    );
    await waitFor(() => expect(within(rules()).queryByText('這些角色另外設定')).toBeNull());
    view.unmount();
  });
});
