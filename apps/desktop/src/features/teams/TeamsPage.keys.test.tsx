import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { teamIds } from '@/ipc/mock/teams/samples';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { rememberPlace } from './placeMemory';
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
  const call = vi.spyOn(connection.client, 'call');
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams, call };
}

/** A member's card in a lane of 陣容. */
const seat = (role: string, name: string) =>
  within(screen.getByRole('region', { name: role }))
    .getAllByRole('button')
    .find(
      (button) =>
        button.dataset.seat !== undefined &&
        button.getAttribute('aria-label')?.startsWith(`${name}，`),
    ) as HTMLElement;

function shownMode(): string | null {
  const modes = screen.getByRole('tablist', { name: '協作模式' });
  return (
    within(modes)
      .getAllByRole('tab')
      .find((tab) => tab.getAttribute('aria-selected') === 'true')?.textContent ?? null
  );
}

describe('the 協作 page’s keys', () => {
  it('switches the modes with ⌘1, ⌘2 and ⌘3', async () => {
    const { user, router } = open('/team?tab=chat');
    await screen.findByRole('tablist', { name: '協作模式' });
    await user.keyboard('{Meta>}2{/Meta}');
    await waitFor(() => expect(router.state.location.search).toMatchObject({ tab: 'lineup' }));
    expect(shownMode()).toBe('陣容');
    await user.keyboard('{Meta>}3{/Meta}');
    await waitFor(() => expect(router.state.location.search).toMatchObject({ tab: 'tasks' }));
    await user.keyboard('{Meta>}1{/Meta}');
    await waitFor(() => expect(router.state.location.search).toMatchObject({ tab: 'chat' }));
    expect(shownMode()).toBe('對話');
  });

  it('starts a new goal with ⇧⌘N from any mode, and leaves ⌘N to 新增帳號', async () => {
    const { user, router } = open('/team?tab=lineup');
    await screen.findByRole('tablist', { name: '協作模式' });
    await user.keyboard('{Meta>}n{/Meta}');
    expect(router.state.location.search).toMatchObject({ tab: 'lineup' });
    await user.keyboard('{Shift>}{Meta>}N{/Meta}{/Shift}');
    await waitFor(() =>
      expect(router.state.location.search).toMatchObject({ tab: 'chat', goal: 'new' }),
    );
    expect(await screen.findByRole('textbox', { name: '跟監工說新目標' })).toBeInTheDocument();
  });

  it('gives the keyboard to the mode it switched to', async () => {
    const { user, router } = open('/team?tab=lineup');
    await screen.findByRole('region', { name: '測試' });
    seat('測試', 'Goose').focus();
    await user.keyboard('{Meta>}3{/Meta}');
    await waitFor(() => expect(router.state.location.search).toMatchObject({ tab: 'tasks' }));
    await waitFor(() => expect(screen.getByRole('tab', { name: '任務' })).toHaveFocus());
  });

  it('waits while a popover is open: the keys belong to it until it closes', async () => {
    const { user, router } = open('/team?tab=lineup');
    await screen.findByRole('region', { name: '測試' });
    await user.click(seat('測試', 'Goose'));
    await screen.findByRole('dialog', { name: 'Goose 在「測試」的設定' });
    await user.keyboard('{Meta>}1{/Meta}');
    await user.keyboard('{Shift>}{Meta>}N{/Meta}{/Shift}');
    expect(router.state.location.search).toMatchObject({ tab: 'lineup' });
    expect(screen.getByRole('dialog', { name: 'Goose 在「測試」的設定' })).toBeInTheDocument();
  });

  it('lets no mode key through while a sheet is open over the page', async () => {
    const { user, router } = open('/team?tab=tasks&file=rules');
    await screen.findByRole('dialog', { name: '團隊檔案' });
    await user.keyboard('{Meta>}1{/Meta}');
    expect(router.state.location.search).toMatchObject({ tab: 'tasks' });
  });
});

describe('coming back to a team', () => {
  it('opens the mode and task view it was left in when the address names none', async () => {
    rememberPlace('g1cmdv', { tab: 'tasks', view: 'map' });
    const { router } = open('/team?team=g1cmdv');
    await waitFor(() => expect(shownMode()).toBe('任務'));
    await waitFor(() =>
      expect(router.state.location.search).toMatchObject({ tab: 'tasks', view: 'map' }),
    );
  });

  it('keeps the mode the address names, and remembers it for next time', async () => {
    rememberPlace('g1cmdv', { tab: 'tasks' });
    open('/team?team=g1cmdv&tab=lineup');
    await waitFor(() => expect(shownMode()).toBe('陣容'));
    await waitFor(() =>
      expect(JSON.parse(localStorage.getItem('cm:teams-place') ?? '{}').g1cmdv).toMatchObject({
        tab: 'lineup',
      }),
    );
  });
});

describe('undoing a member taken out', () => {
  it('puts it back among the members as they are now, after the lane was shown again', async () => {
    const { user, call } = open('/team?tab=lineup');
    await screen.findByRole('region', { name: '測試' });
    await user.click(seat('測試', 'Goose'));
    const popover = await screen.findByRole('dialog', { name: 'Goose 在「測試」的設定' });
    await user.click(within(popover).getByRole('button', { name: '移出測試' }));
    expect(await screen.findByText('已把 Goose 移出「測試」')).toBeInTheDocument();

    // Away to 對話 and back: the lane is drawn anew, then someone else joins the role.
    await user.keyboard('{Meta>}1{/Meta}');
    await waitFor(() => expect(screen.queryByRole('region', { name: '測試' })).toBeNull());
    await user.keyboard('{Meta>}2{/Meta}');
    const testing = await screen.findByRole('region', { name: '測試' });
    await user.click(within(testing).getByRole('button', { name: '加入「測試」的成員' }));
    const menu = await screen.findByRole('menu', { name: '加入「測試」的成員' });
    await user.click(within(menu).getByRole('menuitem', { name: 'Personal' }));
    await waitFor(() =>
      expect(call).toHaveBeenLastCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'testing',
        members: [{ worker: { account: ids.personal }, concurrency: 2 }],
      }),
    );

    await user.click(screen.getByRole('button', { name: '復原' }));
    await waitFor(() =>
      expect(call).toHaveBeenLastCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'testing',
        members: [
          { worker: { agent: 'a4gs' }, concurrency: 1 },
          { worker: { account: ids.personal }, concurrency: 2 },
        ],
      }),
    );
  });
});
