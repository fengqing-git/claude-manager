import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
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
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams };
}

describe('a new goal while its 監工’s Claude Code starts', () => {
  it('shows what waits and says it is starting, then sends it once Claude Code is up', async () => {
    const { user, teams } = open('/team?goal=new');
    teams.holdLeadStarts(true);
    const start = await screen.findByRole('textbox', { name: '跟監工說新目標' });
    await user.type(start, '把設定頁改成兩欄{Enter}');
    const panel = await screen.findByRole('region', { name: '監工主對話：把設定頁改成兩欄' });
    // The daemon calls the goal running; its Claude Code is not up, so nothing says 執行中.
    expect(await within(panel).findByText(/^正在啟動 Personal 的 Claude Code…/)).toBeVisible();
    expect(within(panel).queryByText(/Personal 執行中/)).toBeNull();
    const waiting = await within(panel).findByRole('region', { name: '等著送給監工的訊息' });
    expect(within(waiting).getByText('把設定頁改成兩欄')).toBeVisible();
    expect(within(waiting).getByText('等 Claude Code 準備好就送出')).toBeVisible();
    // The goal's own first message stays: the daemon would count it as delivered.
    expect(within(waiting).queryByRole('button')).toBeNull();

    // What the person adds waits behind it, and can come back into the box.
    const box = within(panel).getByRole('textbox', { name: '跟監工說話' });
    await user.type(box, '順便看一下 Windows{Enter}');
    expect(await within(waiting).findByText('順便看一下 Windows')).toBeVisible();
    const [, mine] = within(waiting).getAllByRole('listitem');
    await user.click(within(mine as HTMLElement).getByRole('button', { name: '撤回' }));
    await waitFor(() => expect(box).toHaveValue('順便看一下 Windows'));
    expect(within(waiting).queryByText('順便看一下 Windows')).toBeNull();

    // Claude Code is up: the first message goes in and the line says it runs.
    act(() => teams.holdLeadStarts(false));
    expect(
      await within(panel).findByText(/^Personal (執行中|準備中)/, {}, { timeout: 3000 }),
    ).toBeVisible();
    expect(within(panel).queryByText(/^正在啟動 /)).toBeNull();
    await waitFor(() =>
      expect(within(panel).queryByRole('region', { name: '等著送給監工的訊息' })).toBeNull(),
    );
  });

  it('says what the person sent while a turn runs waits for it', async () => {
    const { user } = open('/team?goal=o2scrl');
    const panel = await screen.findByRole('region', { name: '監工主對話：桌面版捲動卡頓' });
    const box = await within(panel).findByRole('textbox', { name: '跟監工說話' });
    await user.type(box, '先看 Windows{Enter}');
    await within(panel).findByText(/收到「先看 Windows」|先看 Windows/);
    await user.type(box, '再看 Mac{Enter}');
    const waiting = await within(panel).findByRole('region', { name: '等著送給監工的訊息' });
    expect(within(waiting).getByText('再看 Mac')).toBeVisible();
    expect(within(waiting).getByText('排在這一輪之後送出')).toBeVisible();
  });
});
