import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { MockConnection } from '@/ipc/mock';
import { sampleTeams, teamIds } from '@/ipc/mock/teams/samples';
import { queryKeys } from '@/ipc/queryKeys';
import { asOldDaemon } from './CheckListTestKit';
import { openTeamFile as openWithAnyDaemon } from './teamFileTestKit';

const FOLDER = sampleTeams(Date.now()).find((team) => team.id === teamIds.app)?.folders[0] ?? '';
const checks = () => screen.getByRole('region', { name: '驗收與回報' });
const setProjects = (view: Awaited<ReturnType<typeof openTeamFile>>) =>
  view.call.mock.calls.filter(([method]) => method === 'teams.setProject');

/** The single command is what a daemon from before the check lists edits. */
const openTeamFile = (options: Parameters<typeof openWithAnyDaemon>[0] = {}) =>
  openWithAnyDaemon({
    ...options,
    prepare: async (connection) => {
      asOldDaemon(connection);
      await options.prepare?.(connection);
    },
  });

/** A team whose folder already has this check. */
const withCheck = (command: string) => async (connection: MockConnection) => {
  await connection.client.call('teams.setProject', {
    team: teamIds.app,
    folder: FOLDER,
    checkCommand: command,
  });
};

async function addStep(view: Awaited<ReturnType<typeof openTeamFile>>, step: string) {
  await view.user.click(
    await within(checks()).findByRole('button', { name: '為 claude-manager 加入驗收指令' }),
  );
  await view.user.keyboard(`${step.replace(/[{[]/g, '$&$&')}{Enter}`);
}

describe('check steps', () => {
  it('adds steps as chips and takes one out, sending only the command', async () => {
    const view = await openTeamFile();
    await waitFor(() => expect(checks()).toHaveTextContent('還沒有指令，交回後直接進入待驗收。'));
    await addStep(view, 'pnpm test');
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setProject', {
        team: teamIds.app,
        folder: FOLDER,
        checkCommand: 'pnpm test',
      }),
    );
    await addStep(view, 'pnpm build');
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toMatchObject({
        checkCommand: 'pnpm test && pnpm build',
      }),
    );
    await view.user.click(
      await within(checks()).findByRole('button', { name: '移除驗收指令「pnpm test」' }),
    );
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toMatchObject({ checkCommand: 'pnpm build' }),
    );
    await view.user.click(
      await within(checks()).findByRole('button', { name: '移除驗收指令「pnpm build」' }),
    );
    // Nothing left removes the check, rather than keeping the old one.
    await waitFor(() => expect(setProjects(view).at(-1)?.[1]).toMatchObject({ checkCommand: '' }));
    view.unmount();
  });

  it('puts a step taken out back from the toast, the command as it was', async () => {
    const view = await openTeamFile({ prepare: withCheck('pnpm test && pnpm build') });
    await view.user.click(
      await within(checks()).findByRole('button', { name: '移除驗收指令「pnpm test」' }),
    );
    const toast = await screen.findByRole('alertdialog', { name: /已從驗收拿掉「pnpm test」/ });
    await view.user.click(within(toast).getByRole('button', { name: '復原' }));
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toMatchObject({
        checkCommand: 'pnpm test && pnpm build',
      }),
    );
    expect(
      await within(checks()).findByRole('button', { name: '移除驗收指令「pnpm test」' }),
    ).toBeInTheDocument();
    view.unmount();
  });

  it('puts only the step back once another was added after it, keeping the new one', async () => {
    const view = await openTeamFile({ prepare: withCheck('pnpm test && pnpm build') });
    await view.user.click(
      await within(checks()).findByRole('button', { name: '移除驗收指令「pnpm test」' }),
    );
    const toast = await screen.findByRole('alertdialog', { name: /已從驗收拿掉「pnpm test」/ });
    await addStep(view, 'pnpm lint');
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toMatchObject({
        checkCommand: 'pnpm build && pnpm lint',
      }),
    );
    await view.user.click(within(toast).getByRole('button', { name: '復原' }));
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toMatchObject({
        checkCommand: 'pnpm test && pnpm build && pnpm lint',
      }),
    );
    view.unmount();
  });

  it('leaves a check changed since a whole removal as it is, and says so', async () => {
    const view = await openTeamFile({ prepare: withCheck('cd web; pnpm test') });
    await view.user.click(
      await within(checks()).findByRole('button', { name: '移除 claude-manager 的驗收指令' }),
    );
    const toast = await screen.findByRole('alertdialog', {
      name: /已拿掉 claude-manager 的驗收指令/,
    });
    await addStep(view, 'pnpm lint');
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toMatchObject({ checkCommand: 'pnpm lint' }),
    );
    const sent = setProjects(view).length;
    await view.user.click(within(toast).getByRole('button', { name: '復原' }));
    expect(await screen.findByText('驗收指令之後又改過了，沒有復原')).toBeInTheDocument();
    expect(setProjects(view)).toHaveLength(sent);
    view.unmount();
  });

  it('wraps a step with shell control, so its failure masks no other step', async () => {
    const view = await openTeamFile({ prepare: withCheck('cargo test') });
    await addStep(view, 'pnpm lint || true');
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toMatchObject({
        checkCommand: 'cargo test && ( pnpm lint || true )',
      }),
    );
    expect(
      await within(checks()).findByText(/已經用括號包起來，它的結果不會影響其他步驟/),
    ).toBeVisible();
    // Still a clean list: the wrapped step is one chip, removable on its own.
    await view.user.click(
      await within(checks()).findByRole('button', {
        name: '移除驗收指令「( pnpm lint || true )」',
      }),
    );
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toMatchObject({ checkCommand: 'cargo test' }),
    );
    await addStep(view, 'cd web; pnpm test');
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toMatchObject({
        checkCommand: 'cargo test && ( cd web; pnpm test )',
      }),
    );
    view.unmount();
  });

  it('refuses a step a comment or a substitution would break, saying why', async () => {
    const view = await openTeamFile({ prepare: withCheck('cargo test') });
    const before = setProjects(view).length;
    await addStep(view, 'pnpm lint # quick');
    expect(await within(checks()).findByRole('alert')).toHaveTextContent(
      '這一步有 #，會把後面的步驟也當成註解。',
    );
    // The field keeps what was typed, to fix.
    expect(within(checks()).getByRole('textbox', { name: /新驗收指令/ })).toHaveValue(
      'pnpm lint # quick',
    );
    await view.user.keyboard('{Escape}');
    await addStep(view, 'pnpm test $(cat args)');
    expect(await within(checks()).findByRole('alert')).toHaveTextContent('沒辦法安全地包起來');
    expect(setProjects(view)).toHaveLength(before);
    // Escape ends the step, not the sheet.
    await view.user.keyboard('{Escape}');
    expect(screen.getByRole('dialog', { name: '團隊檔案' })).toBeVisible();
    view.unmount();
  });

  it('shows a command that is not a clean list as one whole chip', async () => {
    const view = await openTeamFile({ prepare: withCheck('cargo test; pnpm lint') });
    const whole = await within(checks()).findByRole('button', {
      name: '編輯 claude-manager 的整段驗收指令',
    });
    expect(whole).toHaveTextContent('cargo test; pnpm lint');
    expect(within(checks()).queryByRole('button', { name: /加入驗收指令/ })).toBeNull();
    view.unmount();
  });

  it('splits a group whole, so taking a step out never breaks the rest', async () => {
    const view = await openTeamFile({ prepare: withCheck('(cd web && pnpm test) && cargo test') });
    expect(
      await within(checks()).findByRole('button', {
        name: '編輯驗收指令「(cd web && pnpm test)」',
      }),
    ).toBeVisible();
    await view.user.click(
      within(checks()).getByRole('button', { name: '移除驗收指令「(cd web && pnpm test)」' }),
    );
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toMatchObject({ checkCommand: 'cargo test' }),
    );
    view.unmount();
  });

  it('edits a step in place, wrapping it when it needs to be', async () => {
    const view = await openTeamFile({ prepare: withCheck('pnpm test && pnpm build') });
    await view.user.click(
      await within(checks()).findByRole('button', { name: '編輯驗收指令「pnpm build」' }),
    );
    const field = within(checks()).getByRole('textbox', { name: /修改驗收指令「pnpm build」/ });
    await view.user.clear(field);
    await view.user.type(field, 'pnpm build || pnpm build:fallback{Enter}');
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toMatchObject({
        checkCommand: 'pnpm test && ( pnpm build || pnpm build:fallback )',
      }),
    );
    view.unmount();
  });

  it('edits the whole command as text, several lines included', async () => {
    const view = await openTeamFile({ prepare: withCheck('pnpm test') });
    await view.user.click(await within(checks()).findByRole('button', { name: '編輯整段指令' }));
    const area = within(checks()).getByRole('textbox', { name: 'claude-manager 的整段驗收指令' });
    expect(area).toHaveValue('pnpm test');
    await view.user.clear(area);
    await view.user.type(area, 'set -e{Enter}pnpm test{Enter}pnpm build');
    await view.user.click(within(checks()).getByRole('button', { name: '儲存' }));
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toEqual({
        team: teamIds.app,
        folder: FOLDER,
        checkCommand: 'set -e\npnpm test\npnpm build',
      }),
    );
    // Several lines are one whole command: one chip, as it is.
    expect(
      await within(checks()).findByRole('button', { name: '編輯 claude-manager 的整段驗收指令' }),
    ).toHaveTextContent('set -e pnpm test pnpm build');
    // Escape ends the text, not the sheet.
    await view.user.click(within(checks()).getByRole('button', { name: '編輯整段指令' }));
    await view.user.keyboard('{Escape}');
    expect(within(checks()).queryByRole('textbox')).toBeNull();
    expect(screen.getByRole('dialog', { name: '團隊檔案' })).toBeVisible();
    view.unmount();
  });

  it('finds a check on the repository the daemon keeps it on, and sends only a new time limit', async () => {
    const repository = FOLDER.split('/').slice(0, -1).join('/');
    const view = await openTeamFile();
    const real = view.original;
    view.call.mockImplementation((async (method: string, params: never) => {
      if (method === 'teams.projects') {
        return [
          {
            team: teamIds.app,
            folder: repository,
            checkCommand: 'make check',
            checkTimeoutMinutes: 10,
          },
        ];
      }
      return real(method as never, params);
    }) as never);
    await view.queryClient.invalidateQueries({ queryKey: queryKeys.teamsProjects(teamIds.app) });
    expect(await within(checks()).findByText('make check')).toBeVisible();
    await view.user.click(
      within(checks()).getByRole('button', { name: 'claude-manager 驗收的時間上限：10 分鐘' }),
    );
    await view.user.click(await screen.findByRole('menuitemradio', { name: '30 分鐘' }));
    await waitFor(() =>
      expect(setProjects(view).at(-1)?.[1]).toEqual({
        team: teamIds.app,
        folder: FOLDER,
        checkTimeoutMinutes: 30,
      }),
    );
    view.unmount();
  });
});
