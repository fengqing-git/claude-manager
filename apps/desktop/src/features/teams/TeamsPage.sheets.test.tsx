import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { goalIds } from '@/ipc/mock/teams/samples';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TeamsPage } from './TeamsPage';
import { teamsMock } from './teamsTestKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

async function open(path: string, { isPersonalIdle = false } = {}) {
  const { connection, teams } = teamsMock();
  dispose = connection.dispose;
  // Personal's one running task, from before teams, would show before the goals it leads.
  if (isPersonalIdle) await connection.client.call('team.cancel', { job: 't7k2a' });
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams };
}

/** The mode the page shows, by its tab; the page behind a sheet is hidden, so it looks there. */
const shownMode = () =>
  screen
    .getAllByRole('tab', { hidden: true })
    .filter((tab) => ['對話', '陣容', '任務'].includes(tab.textContent ?? ''))
    .find((tab) => tab.getAttribute('aria-selected') === 'true')?.textContent;

const noSheet = () => waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

describe('a sheet over a mode', () => {
  it('keeps 對話 while a task opened from the plan shows and after it closes', async () => {
    // An address from before v3, with no mode in it.
    const { user, router } = await open(`/team?goal=${goalIds.roles}`);
    const plan = await screen.findByRole('region', { name: '派工計畫' });
    await user.click(within(plan).getByRole('button', { name: /^依角色派工與換人續接，/ }));
    await waitFor(() => expect(router.state.location.search).toMatchObject({ job: 'tcd01' }));
    await screen.findByRole('dialog');
    expect(shownMode()).toBe('對話');
    await user.keyboard('{Escape}');
    await noSheet();
    expect(shownMode()).toBe('對話');
    expect(router.state.location.search).not.toHaveProperty('job');
    expect(router.state.location.search).not.toMatchObject({ tab: 'tasks' });
  });

  it('keeps 對話 when a task opened from it hands over to its member’s live view', async () => {
    const { user, router } = await open(`/team?goal=${goalIds.roles}`);
    const plan = await screen.findByRole('region', { name: '派工計畫' });
    await user.click(within(plan).getByRole('button', { name: /^依角色派工與換人續接，/ }));
    const task = await screen.findByRole('dialog', { name: /^任務：/ });
    await user.click(within(task).getByRole('button', { name: '看即時對話' }));
    await waitFor(() => expect(router.state.location.search).toHaveProperty('who'));
    await screen.findByRole('dialog', { name: /的即時對話$/ });
    expect(shownMode()).toBe('對話');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(router.state.location.search).not.toHaveProperty('who'));
    expect(shownMode()).toBe('對話');
  });

  it('closes back over the step that opened it, leaving no step behind', async () => {
    const { user, router } = await open(`/team?goal=${goalIds.scroll}`);
    const scene = await screen.findByRole('complementary', { name: '現場' });
    const before = router.state.location.href;
    const chip = (await within(scene).findAllByRole('button', { name: /，/ }))[0] as HTMLElement;
    await user.click(chip);
    await screen.findByRole('dialog');
    expect(router.history.canGoBack()).toBe(true);
    await user.keyboard('{Escape}');
    await noSheet();
    await waitFor(() => expect(router.state.location.href).toBe(before));
    expect(router.history.canGoBack()).toBe(false);
  });

  it('stacks a task opened from a live view, and Escape closes only the task', async () => {
    const { user, router } = await open(
      `/team?goal=${goalIds.scroll}&who=account:${ids.personal}`,
      { isPersonalIdle: true },
    );
    const sheet = await screen.findByRole('dialog', { name: 'Personal 的即時對話' });
    const plan = await within(sheet).findByRole('region', { name: '派工計畫' }, { timeout: 4000 });
    const task = within(plan)
      .getAllByRole('button')
      .find((button) => /，/.test(button.getAttribute('aria-label') ?? '')) as HTMLElement;
    await user.click(task);
    await waitFor(() => expect(router.state.location.search).toHaveProperty('job'));
    await waitFor(() => expect(screen.getAllByRole('dialog', { hidden: true })).toHaveLength(2));
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.getAllByRole('dialog', { hidden: true })).toHaveLength(1));
    expect(screen.getByRole('dialog', { name: 'Personal 的即時對話' })).toBeInTheDocument();
    expect(router.state.location.search).toMatchObject({ who: `account:${ids.personal}` });
    expect(router.state.location.search).not.toHaveProperty('job');
    expect(shownMode()).toBe('對話');
  });

  it('opens a task’s details over the live view and gives the keyboard back to 詳情', async () => {
    const { user } = await open(`/team?who=account:${ids.personal}`);
    const sheet = await screen.findByRole('dialog', { name: 'Personal 的即時對話' });
    await user.click(within(sheet).getByRole('tab', { name: /^它的任務/ }));
    const details = (await within(sheet).findAllByRole('button', { name: '詳情' }))[0];
    await user.click(details as HTMLElement);
    await waitFor(() => expect(screen.getAllByRole('dialog', { hidden: true })).toHaveLength(2));
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.getAllByRole('dialog', { hidden: true })).toHaveLength(1));
    await waitFor(() => expect(details).toHaveFocus());
  });

  it('opens the team file at its rules, saying it opens a dialog and whether it is open', async () => {
    const { user, router } = await open('/team?tab=chat');
    const file = await screen.findByRole('button', { name: '團隊檔案' });
    expect(file).toHaveAttribute('aria-haspopup', 'dialog');
    expect(file).toHaveAttribute('aria-expanded', 'false');
    expect(file).not.toHaveAttribute('aria-pressed');
    await user.click(file);
    await waitFor(() => expect(router.state.location.search).toMatchObject({ file: 'rules' }));
    await screen.findByRole('dialog');
    expect(screen.getByRole('button', { name: '團隊檔案', hidden: true })).toHaveAttribute(
      'aria-expanded',
      'true',
    );
    await user.keyboard('{Escape}');
    await noSheet();
    expect(file).toHaveAttribute('aria-expanded', 'false');
    expect(router.history.canGoBack()).toBe(false);
  });
});
