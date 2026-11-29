import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TeamsPage } from '../TeamsPage';
import { teamsMock } from '../teamsTestKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

function open(path: string, prepare?: (connection: MockConnection) => void) {
  const { connection, teams } = teamsMock();
  dispose = connection.dispose;
  prepare?.(connection);
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams };
}

/** A card's button in a lane, by the start of its title. */
const card = (lane: string, title: string) =>
  within(screen.getByRole('region', { name: lane })).getByRole('button', {
    name: new RegExp(`^${title}`),
  });

describe('the board with the keys', () => {
  it('moves between cards with the arrows and opens the one focused with Enter', async () => {
    const { user, router } = open('/team?tab=tasks');
    await screen.findByRole('region', { name: '程式設計' });
    const first = card('調研', '調研現有協作與額度處理');
    first.focus();

    await user.keyboard('{ArrowDown}');
    expect(card('調研', '比較其他工具的換人策略')).toHaveFocus();
    await user.keyboard('{ArrowDown}');
    // The lane's last card: the key goes nowhere, and the page does not scroll instead.
    expect(card('調研', '比較其他工具的換人策略')).toHaveFocus();
    await user.keyboard('{ArrowUp}');
    expect(first).toHaveFocus();

    await user.keyboard('{ArrowRight}');
    expect(card('UI 設計', '協作頁設計稿與樣稿')).toHaveFocus();
    await user.keyboard('{ArrowRight}');
    expect(card('程式設計', '依角色派工與換人續接')).toHaveFocus();
    await user.keyboard('{End}');
    await user.keyboard('{Home}');
    expect(card('程式設計', '依角色派工與換人續接')).toHaveFocus();
    await user.keyboard('{ArrowLeft}');
    expect(card('UI 設計', '協作頁設計稿與樣稿')).toHaveFocus();

    await user.keyboard('{Enter}');
    expect(
      await screen.findByRole('heading', { name: '協作頁設計稿與樣稿', level: 2 }),
    ).toBeInTheDocument();
    expect(router.state.location.search).toMatchObject({ job: expect.any(String) });
  });
});

describe('the board as it loads', () => {
  it('shows the lanes’ shape while the tasks are read, never 「還沒有任務」', async () => {
    open('/team?tab=tasks', (connection) => {
      const call = connection.client.call.bind(connection.client);
      connection.client.call = ((method: string, params: unknown) =>
        method === 'team.jobs'
          ? new Promise(() => {})
          : call(method as never, params as never)) as typeof connection.client.call;
    });
    expect(await screen.findByRole('status', { name: '正在讀取任務…' })).toBeInTheDocument();
    expect(screen.queryByText('這個團隊還沒有任務')).toBeNull();
  });

  it('says what to do when the team has no tasks yet, and goes there', async () => {
    const { user, router, teams } = open('/team?tab=tasks');
    await screen.findByRole('region', { name: '程式設計' });
    const made = await teams.handlers()['teams.create']({ name: '新專案', folders: [] });
    await router.navigate({ to: '/team', search: { team: made.id, tab: 'tasks' } });
    expect(await screen.findByText('這個團隊還沒有任務')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '告訴監工' }));
    await waitFor(() => expect(router.state.location.search).toMatchObject({ tab: 'chat' }));
  });
});

describe('a card cut short', () => {
  it('shows its whole title when the arrow keys reach it, as on hover', async () => {
    // Laid out, these titles run past their three lines.
    vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockImplementation(function (
      this: HTMLElement,
    ) {
      return this.matches('[data-card-open]') ? 80 : 0;
    });
    const { user } = open('/team?tab=tasks');
    await screen.findByRole('region', { name: '程式設計' });
    card('調研', '調研現有協作與額度處理').focus();
    await user.keyboard('{ArrowDown}');
    expect(card('調研', '比較其他工具的換人策略')).toHaveFocus();
    expect(await screen.findByRole('tooltip')).toHaveTextContent(/^比較其他工具的換人策略/);
    await user.keyboard('{ArrowRight}');
    await waitFor(() =>
      expect(screen.getByRole('tooltip')).toHaveTextContent(/^協作頁設計稿與樣稿/),
    );
  });
});
