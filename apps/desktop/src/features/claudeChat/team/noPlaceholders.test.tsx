import { screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { TeamsPage } from '@/features/teams/TeamsPage';
import { teamsMock } from '@/features/teams/teamsTestKit';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ToolItem } from '../chatModel';
import { TeamTaskCard } from './TeamTaskCard';

/**
 * Every word on screen, dialogs and popovers included: an ICU argument left over shows as `{…}`.
 * A helper's transcript is its own words (code with `${…}` in it), not the app's.
 */
function expectNoPlaceholders() {
  const page = document.body.cloneNode(true) as HTMLElement;
  for (const log of page.querySelectorAll('[role="log"]')) log.remove();
  expect(page.textContent).not.toMatch(/\{[a-zA-Z]+\}/);
}

function card(job: string): ToolItem {
  return {
    kind: 'tool',
    id: `call-${job}`,
    tool: 'mcp__team__delegate',
    input: { account: 'Research', title: job, task: '整理文件' },
    state: 'done',
    output: `{"job":"${job}"}`,
  };
}

describe('collaboration wording on screen', () => {
  it('fills every argument on a finished card, its composer, menu, drawer and dialog', async () => {
    const { user, unmount } = renderWithProviders(
      <TeamTaskCard tabId="tab" tool={card('t3q9b')} />,
    );
    await user.click(await screen.findByRole('button', { name: '回覆 Research' }));
    expectNoPlaceholders();
    await user.click(screen.getByRole('button', { name: '更多動作' }));
    await screen.findByRole('menu');
    expectNoPlaceholders();
    await user.click(screen.getByRole('menuitem', { name: /清理/ }));
    await screen.findByText(/沒有 commit，清理後/);
    expectNoPlaceholders();
    await user.keyboard('{Escape}');
    await user.click(screen.getByRole('button', { name: '查看完整報告' }));
    await within(await screen.findByRole('dialog', { name: '完整報告' })).findByText('做了什麼');
    expectNoPlaceholders();
    unmount();
  });

  it('fills every argument on a running card and the board', async () => {
    const running = renderWithProviders(<TeamTaskCard tabId="tab" tool={card('t7k2a')} />);
    await screen.findByRole('button', { name: '暫停' });
    expectNoPlaceholders();
    running.unmount();
    const { connection } = teamsMock();
    const board = renderWithProviders(<TeamsPage />, {
      route: '/team',
      path: '/team?tab=board',
      connection,
    });
    await screen.findByRole('region', { name: '程式設計' });
    expectNoPlaceholders();
    board.unmount();
    connection.dispose();
  });

  it('fills every argument in a task’s detail, the members and the main conversation', async () => {
    const { connection } = teamsMock();
    const detail = renderWithProviders(<TeamsPage />, {
      route: '/team',
      path: '/team?tab=board&job=tcd02',
      connection,
    });
    await screen.findByRole('region', { name: '交接包' });
    await detail.user.click(await screen.findByRole('button', { name: '換人' }));
    await screen.findByRole('menu');
    expectNoPlaceholders();
    detail.unmount();
    const members = renderWithProviders(<TeamsPage />, {
      route: '/team',
      // A member's page is its live view now, in a sheet over 對話.
      path: '/team?tab=members&who=account:0192f7a0-0001-7000-8000-000000000004',
      connection,
    });
    await screen.findByRole('heading', { name: 'Research', level: 2 });
    expectNoPlaceholders();
    members.unmount();
    const chat = renderWithProviders(<TeamsPage />, { route: '/team', path: '/team', connection });
    await screen.findByRole('region', { name: '派工計畫' });
    expectNoPlaceholders();
    chat.unmount();
    connection.dispose();
  });

  it('says the file list can’t be read now rather than that nothing changed', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const real = connection.client.call.bind(connection.client);
    vi.spyOn(connection.client, 'call').mockImplementation((async (
      method: string,
      params: never,
    ) => {
      const result = await real(method as never, params);
      return method === 'team.report' ? { ...(result as object), files: [] } : result;
    }) as never);
    const { user, unmount } = renderWithProviders(
      <TeamTaskCard tabId="tab" tool={card('t3q9b')} />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '查看完整報告' }));
    const drawer = await screen.findByRole('dialog', { name: '完整報告' });
    expect(await within(drawer).findByText(/目前拿不到檔案清單/)).toBeVisible();
    expect(within(drawer).getByText('變更的檔案（3）')).toBeVisible();
    expect(within(drawer).queryByText('分支上沒有變更檔案。')).toBeNull();
    unmount();
  });
});
