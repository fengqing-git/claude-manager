import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MockConnection } from '@/ipc/mock';
import { sampleTeams, teamIds } from '@/ipc/mock/teams/samples';
import type { TeamCheckDef } from '@/ipc/types';
import { asListDaemon, asOldDaemon } from './CheckListTestKit';
import { openTeamFile } from './teamFileTestKit';

const FOLDER = sampleTeams(Date.now()).find((team) => team.id === teamIds.app)?.folders[0] ?? '';
const part = () => screen.getByRole('region', { name: '驗收與回報' });
const list = () => within(part()).getByRole('list', { name: 'claude-manager 的驗收清單' });
const findList = () => within(part()).findByRole('list', { name: 'claude-manager 的驗收清單' });
type View = Awaited<ReturnType<typeof openTeamFile>>;
const sentLists = (view: View) =>
  view.call.mock.calls
    .filter(([method]) => method === 'teams.setProject')
    .map(([, params]) => params as { checks?: TeamCheckDef[]; checkCommand?: string });

const DEFAULT: TeamCheckDef = {
  id: 'default',
  command: 'cargo test',
  timeoutMinutes: 10,
  when: ['task'],
};
const LINT: TeamCheckDef = {
  id: 'lint',
  name: 'Lint 與型別檢查',
  command: 'pnpm lint',
  timeoutMinutes: 15,
  when: ['task', 'merge'],
};

/** A daemon that keeps lists, the folder holding these checks. */
const withList =
  (checks: TeamCheckDef[] = []) =>
  async (connection: MockConnection) => {
    asListDaemon(connection);
    if (checks.length > 0) {
      await connection.client.call('teams.setProject', {
        team: teamIds.app,
        folder: FOLDER,
        checks,
      });
    }
  };

describe('the check list', () => {
  it('keeps the single command for a daemon from before the lists', async () => {
    await openTeamFile({ prepare: async (connection) => asOldDaemon(connection) });
    await waitFor(() => expect(part()).toHaveTextContent('還沒有指令，交回後直接進入待驗收。'));
    expect(within(part()).queryByText('驗收清單')).toBeNull();
    expect(within(part()).queryByText(/只有你能在這裡寫或修改/)).toBeNull();
  });

  it('says who writes the commands, and adds a check with an id from its name', async () => {
    const view = await openTeamFile({ prepare: withList() });
    expect(await within(part()).findByText(/只有你能在這裡寫或修改/)).toBeVisible();
    expect(part()).toHaveTextContent('監工只能依代號挑選要跑哪幾項，不能寫新的，也不能改。');
    expect(part()).toHaveTextContent('還沒有驗收，任務交回後直接進入待驗收。');
    await view.user.click(
      within(part()).getByRole('button', { name: '為 claude-manager 加入驗收' }),
    );
    const editor = within(part()).getByRole('group', { name: '新的驗收' });
    await view.user.type(within(editor).getByRole('textbox', { name: '名稱' }), 'Lint 與型別檢查');
    expect(within(editor).getByRole('textbox', { name: '代號' })).toHaveValue('lint');
    await view.user.type(within(editor).getByRole('textbox', { name: '指令' }), 'pnpm lint');
    await view.user.click(within(editor).getByRole('button', { name: '加入' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setProject', {
        team: teamIds.app,
        folder: FOLDER,
        checks: [
          {
            id: 'lint',
            name: 'Lint 與型別檢查',
            command: 'pnpm lint',
            timeoutMinutes: 10,
            when: ['task'],
          },
        ],
      }),
    );
    const row = await within(list()).findByRole('listitem');
    expect(row).toHaveTextContent('Lint 與型別檢查');
    expect(row).toHaveTextContent('pnpm lint');
    expect(within(part()).queryByRole('group', { name: '新的驗收' })).toBeNull();
    // The focus is back on 加入驗收, for another.
    await waitFor(() =>
      expect(
        within(part()).getByRole('button', { name: '為 claude-manager 加入驗收' }),
      ).toHaveFocus(),
    );
    view.unmount();
  });

  it('marks the original command and edits a check in place, the whole list sent', async () => {
    const view = await openTeamFile({ prepare: withList([DEFAULT, LINT]) });
    const rows = await within(await findList()).findAllByRole('listitem');
    expect(rows[0]).toHaveTextContent('原本的驗收指令');
    expect(rows[1]).not.toHaveTextContent('原本的驗收指令');
    await view.user.click(within(part()).getByRole('button', { name: '編輯「Lint 與型別檢查」' }));
    const editor = within(part()).getByRole('group', { name: '編輯「Lint 與型別檢查」' });
    const command = within(editor).getByRole('textbox', { name: '指令' });
    await view.user.clear(command);
    await view.user.type(command, 'pnpm lint{Enter}pnpm typecheck');
    await view.user.click(within(editor).getByRole('button', { name: '儲存' }));
    await waitFor(() =>
      expect(sentLists(view).at(-1)).toEqual({
        team: teamIds.app,
        folder: FOLDER,
        checks: [DEFAULT, { ...LINT, command: 'pnpm lint\npnpm typecheck' }],
      }),
    );
    expect(sentLists(view).at(-1)).not.toHaveProperty('checkCommand');
    view.unmount();
  });

  it('keeps the original command’s id, and says what renaming another id does', async () => {
    const view = await openTeamFile({ prepare: withList([DEFAULT, LINT]) });
    await view.user.click(await within(part()).findByRole('button', { name: '編輯「default」' }));
    const fixed = within(part()).getByRole('textbox', { name: '代號' });
    expect(fixed).toHaveAttribute('readonly');
    expect(part()).toHaveTextContent('原本的驗收指令固定用這個代號。');
    await view.user.keyboard('{Escape}');
    expect(screen.getByRole('dialog', { name: '團隊檔案' })).toBeVisible();
    await view.user.click(within(part()).getByRole('button', { name: '編輯「Lint 與型別檢查」' }));
    const id = within(part()).getByRole('textbox', { name: '代號' });
    await view.user.clear(id);
    await view.user.type(id, 'lint-all');
    expect(part()).toHaveTextContent('已經指名「lint」的任務，會找不到這一項。');
    view.unmount();
  });

  it('says what is wrong on the check before sending it', async () => {
    const view = await openTeamFile({ prepare: withList([DEFAULT]) });
    await view.user.click(
      await within(part()).findByRole('button', { name: '為 claude-manager 加入驗收' }),
    );
    const editor = within(part()).getByRole('group', { name: '新的驗收' });
    const id = within(editor).getByRole('textbox', { name: '代號' });
    await view.user.type(id, 'Default');
    expect(editor).toHaveTextContent('代號只能用小寫英文字母、數字、- 和 _。');
    await view.user.clear(id);
    await view.user.type(id, 'default');
    expect(editor).toHaveTextContent('這個專案已經有代號「default」了。');
    const sent = sentLists(view).length;
    // Enter in a one-line field keeps the check, or says what is still missing.
    await view.user.clear(id);
    await view.user.type(id, 'unit{Enter}');
    expect(editor).toHaveTextContent('請填要執行的指令。');
    expect(sentLists(view)).toHaveLength(sent);
    view.unmount();
  });

  it('changes when a check runs from its sentence, each choice explained', async () => {
    const view = await openTeamFile({ prepare: withList([DEFAULT, LINT]) });
    await view.user.click(
      await within(part()).findByRole('button', { name: '「default」何時執行：每個任務後' }),
    );
    const merge = await screen.findByRole('menuitemcheckbox', { name: '每次合併後' });
    expect(merge).toHaveAccessibleDescription(/分支往前移之前執行/);
    await view.user.click(merge);
    await waitFor(() =>
      expect(sentLists(view).at(-1)?.checks?.[0]).toEqual({ ...DEFAULT, when: ['task', 'merge'] }),
    );
    await view.user.keyboard('{Escape}');
    await view.user.click(
      within(part()).getByRole('button', { name: '「default」在哪裡執行：任務執行的地方' }),
    );
    const linux = await screen.findByRole('menuitemradio', { name: 'Linux' });
    expect(linux).toHaveAccessibleDescription(/一律在帳號的 Linux 執行/);
    await view.user.click(linux);
    await waitFor(() =>
      expect(sentLists(view).at(-1)?.checks?.[0]).toMatchObject({ platform: 'linux' }),
    );
    view.unmount();
  });

  it('moves a check with the keyboard, sending the new order once it is put down', async () => {
    const view = await openTeamFile({ prepare: withList([DEFAULT, LINT]) });
    const grip = await within(part()).findByRole('button', {
      name: '調整「Lint 與型別檢查」的順序',
    });
    expect(grip).toHaveAccessibleDescription(/按空白鍵拿起/);
    act(() => grip.focus());
    const sent = sentLists(view).length;
    await view.user.keyboard(' ');
    await view.user.keyboard('{ArrowUp}');
    // Shown in its new place while lifted, not yet sent.
    const lifted = within(list()).getAllByRole('listitem');
    expect(lifted[0]).toHaveTextContent('Lint 與型別檢查');
    expect(sentLists(view)).toHaveLength(sent);
    await view.user.keyboard(' ');
    await waitFor(() => expect(sentLists(view).at(-1)?.checks).toEqual([LINT, DEFAULT]));
    expect(
      within(part()).getByRole('button', { name: '調整「Lint 與型別檢查」的順序' }),
    ).toHaveFocus();
    // Escape puts a lifted check back, and leaves the sheet open.
    await view.user.keyboard(' {ArrowDown}{Escape}');
    expect(within(list()).getAllByRole('listitem')[0]).toHaveTextContent('Lint 與型別檢查');
    expect(sentLists(view).at(-1)?.checks).toEqual([LINT, DEFAULT]);
    expect(screen.getByRole('dialog', { name: '團隊檔案' })).toBeVisible();
    view.unmount();
  });

  it('moves a check by dragging its grip', async () => {
    const view = await openTeamFile({ prepare: withList([DEFAULT, LINT]) });
    const grip = await within(part()).findByRole('button', { name: '調整「default」的順序' });
    await view.user.pointer([
      { keys: '[MouseLeft>]', target: grip, coords: { clientX: 10, clientY: 10 } },
      { coords: { clientX: 10, clientY: 60 } },
      { coords: { clientX: 10, clientY: 120 } },
      { keys: '[/MouseLeft]' },
    ]);
    await waitFor(() => expect(sentLists(view).at(-1)?.checks).toEqual([LINT, DEFAULT]));
    view.unmount();
  });

  it('marks the row the daemon refused, in plain words', async () => {
    const view = await openTeamFile({ prepare: withList([DEFAULT, LINT]) });
    const real = view.original;
    view.call.mockImplementation((async (method: string, params: never) => {
      if (method === 'teams.setProject') {
        throw new DaemonError(
          apiError('invalid_request', 'check 1 is not valid', {
            field: 'checks',
            index: '1',
            reason: 'bad_name',
          }),
        );
      }
      return real(method as never, params);
    }) as never);
    await view.user.click(
      await within(part()).findByRole('button', {
        name: '「Lint 與型別檢查」的時間上限：15 分鐘',
      }),
    );
    await view.user.click(await screen.findByRole('menuitemradio', { name: '30 分鐘' }));
    const rows = within(list()).getAllByRole('listitem');
    expect(await within(rows[1] as HTMLElement).findByRole('alert')).toHaveTextContent(
      '這一項的名稱太長或不只一行',
    );
    expect(within(rows[0] as HTMLElement).queryByRole('alert')).toBeNull();
    view.unmount();
  });

  it('says a refusal it does not know plainly on the row', async () => {
    const view = await openTeamFile({ prepare: withList([DEFAULT, LINT]) });
    const real = view.original;
    view.call.mockImplementation((async (method: string, params: never) => {
      if (method === 'teams.setProject') {
        throw new DaemonError(
          apiError('invalid_request', 'no', { field: 'checks', index: '0', reason: 'new_reason' }),
        );
      }
      return real(method as never, params);
    }) as never);
    await view.user.click(
      await within(part()).findByRole('button', { name: '「default」的時間上限：10 分鐘' }),
    );
    await view.user.click(await screen.findByRole('menuitemradio', { name: '20 分鐘' }));
    const rows = within(list()).getAllByRole('listitem');
    expect(await within(rows[0] as HTMLElement).findByRole('alert')).toHaveTextContent(
      'Claude Manager 沒有存下這一項，請檢查內容後再試一次。',
    );
    view.unmount();
  });

  it('removes a check and puts it back from the toast', async () => {
    const view = await openTeamFile({ prepare: withList([DEFAULT, LINT]) });
    await view.user.click(await within(part()).findByRole('button', { name: '移除「default」' }));
    await waitFor(() => expect(sentLists(view).at(-1)?.checks).toEqual([LINT]));
    // The focus moves to the check that took its place.
    await waitFor(() =>
      expect(within(part()).getByRole('button', { name: '編輯「Lint 與型別檢查」' })).toHaveFocus(),
    );
    const toast = await screen.findByRole('alertdialog', { name: /已移除驗收「default」/ });
    await view.user.click(within(toast).getByRole('button', { name: '復原' }));
    await waitFor(() => expect(sentLists(view).at(-1)?.checks).toEqual([DEFAULT, LINT]));
    view.unmount();
  });

  it('keeps a check being typed when the sheet closes, and asks when it cannot', async () => {
    const view = await openTeamFile({ prepare: withList() });
    await view.user.click(
      await within(part()).findByRole('button', { name: '為 claude-manager 加入驗收' }),
    );
    await view.user.type(within(part()).getByRole('textbox', { name: '名稱' }), 'Unit tests');
    await view.user.click(within(view.sheet).getByRole('button', { name: '完成' }));
    // No command yet: it cannot be kept as it stands.
    const ask = await screen.findByRole('alertdialog', { name: '有些改動還不能存好' });
    await view.user.click(within(ask).getByRole('button', { name: '回去修改' }));
    expect(view.closed).not.toHaveBeenCalled();
    expect(part()).toHaveTextContent('請填要執行的指令。');
    await view.user.type(within(part()).getByRole('textbox', { name: '指令' }), 'cargo test');
    await view.user.click(within(view.sheet).getByRole('button', { name: '完成' }));
    await waitFor(() =>
      expect(sentLists(view).at(-1)?.checks).toEqual([
        {
          id: 'unit-tests',
          name: 'Unit tests',
          command: 'cargo test',
          timeoutMinutes: 10,
          when: ['task'],
        },
      ]),
    );
    await waitFor(() => expect(view.closed).toHaveBeenCalledWith(false));
    view.unmount();
  });
});
