import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { DaemonError } from '@/ipc/errors';
import { sampleTeams, teamIds } from '@/ipc/mock/teams/samples';
import { queryKeys } from '@/ipc/queryKeys';
import type { Team } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { checksHolder } from '../settings/projects/checksAdapter';
import { TeamsPage } from '../TeamsPage';
import { teamsMock } from '../teamsTestKit';
import { asOldDaemon } from './CheckListTestKit';
import { openTeamFile } from './teamFileTestKit';

const FOLDER = sampleTeams(Date.now()).find((team) => team.id === teamIds.app)?.folders[0] ?? '';
const part = (name: string) => screen.getByRole('region', { name });

describe('the team file sheet', () => {
  it('opens on the section the address names, its heading under the focus', async () => {
    const view = await openTeamFile({ section: 'checks' });
    expect(within(view.sheet).getByRole('heading', { name: '團隊檔案' })).toBeVisible();
    await waitFor(() =>
      expect(within(view.sheet).getByRole('heading', { name: '驗收與回報' })).toHaveFocus(),
    );
    expect(view.sheet).toHaveTextContent('改動會自動存好，從下一個任務開始生效。');
    view.unmount();
  });

  it('opens from the page’s address over 陣容, and 完成 closes it', async () => {
    const { connection } = teamsMock();
    const view = renderWithProviders(<TeamsPage />, {
      path: '/team?tab=lineup&file=memory',
      route: '/team',
      connection,
    });
    const sheet = await screen.findByRole('dialog', { name: '團隊檔案' });
    await waitFor(() =>
      expect(within(sheet).getByRole('heading', { name: '團隊記憶' })).toHaveFocus(),
    );
    await view.user.click(within(sheet).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '團隊檔案' })).toBeNull());
    expect(view.router.state.location.search).not.toHaveProperty('file');
    view.unmount();
  });
});

describe('驗收與回報', () => {
  it('sets when 監工 hears of reviews, as sentences', async () => {
    const view = await openTeamFile();
    const checks = part('驗收與回報');
    await view.user.click(
      await within(checks).findByRole('button', { name: '驗收結果最多等多久：30 分鐘' }),
    );
    await view.user.click(await screen.findByRole('menuitemradio', { name: '10 分鐘' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setReviewPolicy', {
        team: teamIds.app,
        digestMinutes: 10,
      }),
    );
    await view.user.click(within(checks).getByRole('button', { name: '累積幾個再一起送：5 個' }));
    await view.user.click(await screen.findByRole('menuitemradio', { name: '3 個' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setReviewPolicy', {
        team: teamIds.app,
        digestTasks: 3,
      }),
    );
    await view.user.click(
      within(checks).getByRole('button', { name: '同樣的錯誤連續幾次就交給監工：3 次' }),
    );
    await view.user.click(await screen.findByRole('menuitemradio', { name: '2 次' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setReviewPolicy', {
        team: teamIds.app,
        checkRounds: 2,
      }),
    );
    // Sent at once, the sentence has no count to gather.
    await view.user.click(
      within(checks).getByRole('button', { name: '驗收結果最多等多久：10 分鐘' }),
    );
    await view.user.click(await screen.findByRole('menuitemradio', { name: '不等，馬上' }));
    await waitFor(() =>
      expect(within(checks).queryByRole('button', { name: /^累積幾個再一起送/ })).toBeNull(),
    );
    expect(checks).toHaveTextContent('主對話閒置 30 分鐘後先休息，你一說話就回來。固定');
    view.unmount();
  });
});

describe('closing keeps what is being typed', () => {
  it('keeps the memory’s words, a new name and a typed step on 完成', async () => {
    const view = await openTeamFile({ prepare: async (connection) => asOldDaemon(connection) });
    const memory = screen.getByRole('region', { name: '團隊記憶' });
    await view.user.click(await within(memory).findByRole('button', { name: '編輯' }));
    await view.user.type(
      within(memory).getByRole('textbox', { name: '團隊記憶' }),
      '{Control>}{End}{/Control}{Enter}- 關閉時要存好',
    );
    const name = within(part('團隊')).getByRole('textbox', { name: '團隊名稱' });
    await view.user.clear(name);
    await view.user.type(name, '新的名字');
    await view.user.click(
      await within(part('驗收與回報')).findByRole('button', {
        name: '為 claude-manager 加入驗收指令',
      }),
    );
    await view.user.keyboard('pnpm test');
    await view.user.click(within(view.sheet).getByRole('button', { name: '完成' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setMemory', {
        team: teamIds.app,
        text: expect.stringContaining('- 關閉時要存好'),
        revision: 4,
      }),
    );
    expect(view.call).toHaveBeenCalledWith('teams.update', { team: teamIds.app, name: '新的名字' });
    expect(view.call).toHaveBeenCalledWith(
      'teams.setProject',
      expect.objectContaining({ checkCommand: 'pnpm test' }),
    );
    await waitFor(() => expect(view.closed).toHaveBeenCalledWith(false));
    view.unmount();
  });

  it('asks before dropping an edit it cannot keep, and stays open to fix it', async () => {
    const view = await openTeamFile({ prepare: async (connection) => asOldDaemon(connection) });
    await view.user.click(
      await within(part('驗收與回報')).findByRole('button', {
        name: '為 claude-manager 加入驗收指令',
      }),
    );
    await view.user.keyboard('pnpm lint # quick');
    await view.user.click(within(view.sheet).getByRole('button', { name: '完成' }));
    const ask = await screen.findByRole('alertdialog', { name: '有些改動還不能存好' });
    await view.user.click(within(ask).getByRole('button', { name: '回去修改' }));
    expect(view.closed).not.toHaveBeenCalled();
    expect(within(part('驗收與回報')).getByRole('alert')).toHaveTextContent('這一步有 #');
    await view.user.click(within(view.sheet).getByRole('button', { name: '完成' }));
    await view.user.click(
      within(await screen.findByRole('alertdialog', { name: '有些改動還不能存好' })).getByRole(
        'button',
        { name: '放棄改動並關閉' },
      ),
    );
    expect(view.closed).toHaveBeenCalledWith(false);
    expect(view.call.mock.calls.some(([method]) => method === 'teams.setProject')).toBe(false);
    view.unmount();
  });

  it('ends a field’s edit on Escape without closing, and keeps it when the sheet then closes', async () => {
    const view = await openTeamFile();
    const memory = screen.getByRole('region', { name: '團隊記憶' });
    await view.user.click(await within(memory).findByRole('button', { name: '編輯' }));
    await view.user.type(
      within(memory).getByRole('textbox', { name: '團隊記憶' }),
      '{Control>}{End}{/Control}{Enter}- 按了 Escape',
    );
    await view.user.keyboard('{Escape}');
    expect(view.closed).not.toHaveBeenCalled();
    expect(within(memory).getByRole('textbox', { name: '團隊記憶' })).not.toHaveFocus();
    // The next Escape closes the sheet, keeping the words first.
    await view.user.keyboard('{Escape}');
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith(
        'teams.setMemory',
        expect.objectContaining({ text: expect.stringContaining('- 按了 Escape') }),
      ),
    );
    await waitFor(() => expect(view.closed).toHaveBeenCalledWith(false));
    view.unmount();
  });
});

describe('專案資料夾 and the team', () => {
  it('makes a folder the main one and takes one out', async () => {
    const view = await openTeamFile({
      prepare: async (connection) => {
        await connection.client.call('teams.update', {
          team: teamIds.app,
          folders: [FOLDER, `${FOLDER}-site`],
        });
      },
    });
    const folders = part('專案資料夾');
    expect(within(folders).getByText('主要')).toBeVisible();
    await view.user.click(
      within(folders).getByRole('button', { name: '把「claude-manager-site」設為主要' }),
    );
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.update', {
        team: teamIds.app,
        folders: [`${FOLDER}-site`, FOLDER],
      }),
    );
    await view.user.click(
      await within(folders).findByRole('button', { name: '把「claude-manager」移出團隊' }),
    );
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.update', {
        team: teamIds.app,
        folders: [`${FOLDER}-site`],
      }),
    );
    view.unmount();
  });

  it('puts a folder taken out back where it was, from the toast', async () => {
    const view = await openTeamFile({
      prepare: async (connection) => {
        await connection.client.call('teams.update', {
          team: teamIds.app,
          folders: [FOLDER, `${FOLDER}-site`],
        });
      },
    });
    const folders = part('專案資料夾');
    await view.user.click(
      await within(folders).findByRole('button', { name: '把「claude-manager」移出團隊' }),
    );
    const toast = await screen.findByRole('alertdialog', {
      name: /已從團隊移除「claude-manager」/,
    });
    await view.user.click(within(toast).getByRole('button', { name: '復原' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.update', {
        team: teamIds.app,
        folders: [FOLDER, `${FOLDER}-site`],
      }),
    );
    expect(
      await within(folders).findByRole('button', { name: '把「claude-manager-site」設為主要' }),
    ).toBeInTheDocument();
    view.unmount();
  });

  it('renames the team, Escape putting the name back', async () => {
    const view = await openTeamFile();
    const name = within(part('團隊')).getByRole('textbox', { name: '團隊名稱' });
    await view.user.clear(name);
    await view.user.type(name, '新名字');
    await view.user.keyboard('{Escape}');
    expect(name).toHaveValue('Claude Manager 開發');
    expect(screen.getByRole('dialog', { name: '團隊檔案' })).toBeVisible();
    await view.user.clear(name);
    await view.user.type(name, '協作重構{Enter}');
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.update', {
        team: teamIds.app,
        name: '協作重構',
      }),
    );
    view.unmount();
  });

  it('names a team an account’s old 協作 became after that account', async () => {
    const view = await openTeamFile({ team: teamIds.work });
    expect(within(part('團隊')).getByRole('textbox', { name: '團隊名稱' })).toHaveValue(
      'Work 的團隊',
    );
    view.unmount();
  });

  it('asks before deleting the team, and again before cancelling what runs', async () => {
    const view = await openTeamFile();
    const real = view.original;
    view.call.mockImplementation((async (method: string, params: never) => {
      if (method === 'teams.delete' && !(params as { cancel: boolean }).cancel) {
        throw new DaemonError({ code: 'busy', message: 'the team has tasks running' });
      }
      return real(method as never, params);
    }) as never);
    await view.user.click(within(part('團隊')).getByRole('button', { name: '刪除團隊…' }));
    const ask = await screen.findByRole('alertdialog', { name: '刪除「Claude Manager 開發」？' });
    await view.user.click(within(ask).getByRole('button', { name: '刪除團隊' }));
    const busy = await screen.findByRole('alertdialog', {
      name: '「Claude Manager 開發」還有工作在進行',
    });
    await view.user.click(within(busy).getByRole('button', { name: '取消工作並刪除' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.delete', {
        team: teamIds.app,
        cancel: true,
      }),
    );
    // The team leaves the list at once, its caches with it.
    await waitFor(() =>
      expect(
        view.queryClient
          .getQueryData<Team[]>(queryKeys.teams)
          ?.some((one) => one.id === teamIds.app),
      ).toBe(false),
    );
    expect(view.queryClient.getQueryData(queryKeys.teamsProjects(teamIds.app))).toBeUndefined();
    view.unmount();
  });
});

describe('the account a team’s folders are shared with first', () => {
  it('is the account it came from, else its first 監工 account', () => {
    const base = {
      id: 'g1',
      folders: [],
      rules: { fiveHourSwitches: false, failuresSwitch: true, failuresBeforeSwitch: 3 },
      factoryRunning: true,
      createdAt: '',
      updatedAt: '',
    };
    expect(checksHolder({ ...base, fromAccount: 'w', roles: [] })).toBe('w');
    expect(
      checksHolder({
        ...base,
        roles: [
          {
            id: 'lead',
            avatar: { kind: 'icon', icon: 'lead', color: 'amber' },
            rules: {},
            members: [
              { worker: { agent: 'x' }, name: 'X', concurrency: 1, running: 0 },
              { worker: { account: 'p' }, name: 'P', concurrency: 1, running: 0 },
            ],
          },
        ],
      }),
    ).toBe('p');
    expect(checksHolder({ ...base, roles: [] })).toBeNull();
  });
});
