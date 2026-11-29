import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { teamIds } from '@/ipc/mock/teams/samples';
import { useTeam } from '@/ipc/teamsQueries';
import type { TeamWorkerRest } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LineupTab } from './LineupTab';

function Live() {
  const { data } = useTeam(teamIds.app);
  return data ? <LineupTab team={data} /> : null;
}

const HOUR = 60 * 60_000;

/**
 * 陣容 with workers resting: the sample rests (Goose and Personal at their usage limits), or
 * the rests given, as `team.rests` reads them.
 */
async function setup(rests?: (now: number) => TeamWorkerRest[]) {
  const connection = createMockConnection({ live: false, latency: 0 });
  if (!rests) connection.scenarios.restWorkers();
  const original = connection.client.call.bind(connection.client);
  const call = vi.spyOn(connection.client, 'call');
  if (rests) {
    call.mockImplementation((async (method: string, params: never) =>
      method === 'team.rests' ? rests(Date.now()) : original(method as never, params)) as never);
  }
  const view = renderWithProviders(<Live />, { connection });
  await screen.findByRole('region', { name: '監工' });
  return { ...view, call, original };
}

const lane = (name: string, hidden = false) => screen.getByRole('region', { name, hidden });
/** A member's card, found in the page even while a popover hides the rest from the tree. */
const card = (role: string, name: string) =>
  [...lane(role, true).querySelectorAll<HTMLElement>('[data-seat]')].find((button) =>
    button.getAttribute('aria-label')?.startsWith(`${name}，`),
  ) as HTMLElement;
const faceState = (element: HTMLElement) =>
  element.querySelector('[data-state]')?.getAttribute('data-state');

async function openPopover(view: Awaited<ReturnType<typeof setup>>, role: string, name: string) {
  await waitFor(() =>
    expect(card(role, name)).toHaveAccessibleName(/，(用量|5 小時|本週|剛開始|已|沙箱|工具)/),
  );
  await view.user.click(card(role, name));
  return screen.findByRole('dialog', { name: `${name} 在「${role}」的設定` });
}

describe('現在試試 in 陣容', () => {
  it('shows an agent’s usage-limit rest and ends it now', async () => {
    const view = await setup();
    await waitFor(() => expect(card('測試', 'Goose')).toHaveAccessibleName(/用量已達上限，.+恢復/));
    expect(faceState(card('測試', 'Goose'))).toBe('resting');
    const popover = await openPopover(view, '測試', 'Goose');
    const rest = within(popover).getByRole('region', { name: '暫停派工' });
    expect(rest).toHaveTextContent(/用量已達上限，.+恢復/);
    expect(rest).toHaveTextContent('主帳號以名字指定交給它的任務仍會開始');
    expect(rest).toHaveTextContent(
      '下一個任務會先交給它；如果用量其實還沒恢復，它會再暫停到恢復時間。',
    );
    await view.user.click(within(rest).getByRole('button', { name: '現在試試' }));
    await waitFor(() => expect(view.call).toHaveBeenCalledWith('team.endRest', { agent: 'a4gs' }));
    expect(await screen.findByText('「Goose」恢復派工')).toBeVisible();
    // The card leaves its rest with it.
    await waitFor(() => expect(faceState(card('測試', 'Goose'))).not.toBe('resting'));
    expect(card('測試', 'Goose')).not.toHaveAccessibleName(/用量已達上限/);
    expect(within(popover).queryByRole('region', { name: '暫停派工' })).toBeNull();
    view.unmount();
  });

  it('ends an account’s usage-limit rest by the account', async () => {
    const view = await setup();
    const popover = await openPopover(view, 'UI 設計', 'Personal');
    const rest = within(popover).getByRole('region', { name: '暫停派工' });
    expect(rest).toHaveTextContent(/5 小時額度用完，.+恢復/);
    expect(rest).toHaveTextContent('用量恢復前不派任務給它，主帳號以名字指定的也會等');
    await view.user.click(within(rest).getByRole('button', { name: '現在試試' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('team.endRest', { helper: ids.personal }),
    );
    expect(await screen.findByText('「Personal」恢復派工')).toBeVisible();
    view.unmount();
  });

  it('offers it after failed starts too, with what trying means then', async () => {
    const view = await setup((now) => [
      {
        agent: 'a1cx',
        name: 'Codex',
        until: new Date(now + HOUR).toISOString(),
        reason: 'start_failures',
      },
    ]);
    const popover = await openPopover(view, '調研', 'Codex');
    const rest = within(popover).getByRole('region', { name: '暫停派工' });
    expect(rest).toHaveTextContent(/剛開始就失敗，.+前暫不派工/);
    expect(rest).toHaveTextContent('如果還是一開始就失敗，會再暫停一段時間。');
    await view.user.click(within(rest).getByRole('button', { name: '現在試試' }));
    await waitFor(() => expect(view.call).toHaveBeenCalledWith('team.endRest', { agent: 'a1cx' }));
    view.unmount();
  });

  it('shows other rests with their hint and no button', async () => {
    const view = await setup(() => [
      { helper: ids.work, name: 'Work', reason: 'sign_in_ended' },
      { helper: ids.research, name: 'Research', reason: 'memory_low' },
      { helper: ids.clientA, name: 'Client A', reason: 'connections_full' },
      { agent: 'a4gs', name: 'Goose', reason: 'held' },
    ]);
    const cases = [
      ['程式設計', 'Work', '已登出，重新登入前不派工', '狀況解除後自動開始'],
      ['程式設計', 'Research', '沙箱記憶體不足，空出記憶體才派工', '空出記憶體後'],
      ['程式設計', 'Client A', '工具連線開太多，等一些關閉才派工', '狀況解除後自動開始'],
      ['測試', 'Goose', '已暫停，恢復前不派工', '關掉下面的「暫停這位成員」就恢復派工'],
    ] as const;
    for (const [role, name, text, hint] of cases) {
      await waitFor(() => expect(card(role, name)).toHaveAccessibleName(new RegExp(text)));
      await view.user.click(card(role, name));
      const popover = await screen.findByRole('dialog', { name: `${name} 在「${role}」的設定` });
      const rest = within(popover).getByRole('region', { name: '暫停派工' });
      expect(rest).toHaveTextContent(text);
      expect(rest).toHaveTextContent(hint);
      expect(within(rest).queryByRole('button', { name: '現在試試' })).toBeNull();
      await view.user.keyboard('{Escape}');
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    }
    expect(faceState(card('測試', 'Goose'))).toBe('paused');
    expect(faceState(card('程式設計', 'Work'))).toBe('problem');
    expect(view.call.mock.calls.some(([method]) => method === 'team.endRest')).toBe(false);
    view.unmount();
  });

  it('says why when trying now is refused', async () => {
    const view = await setup();
    view.call.mockImplementation((async (method: string, params: never) => {
      if (method === 'team.endRest') throw new Error('the background service is busy');
      return view.original(method as never, params);
    }) as never);
    const popover = await openPopover(view, '測試', 'Goose');
    await view.user.click(within(popover).getByRole('button', { name: '現在試試' }));
    expect((await screen.findAllByRole('alertdialog')).length).toBeGreaterThan(0);
    expect(screen.queryByText('「Goose」恢復派工')).toBeNull();
    expect(within(popover).getByRole('region', { name: '暫停派工' })).toBeVisible();
    view.unmount();
  });
});
