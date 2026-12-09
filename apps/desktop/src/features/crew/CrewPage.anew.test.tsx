// 駕駛員 goes on in a new conversation: offered first when it could not get ready, and from the goal's
// menu (docs/crew.md, 駕駛員).
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { goalIds, type MockCrew } from '@/ipc/mock/crew';
import type { CrewGoal } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from './CrewPage';
import { crewMock, findLead } from './crewTestKit';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  dispose?.();
  dispose = null;
});

async function open(prepare: (crew: MockCrew, goal: CrewGoal) => void) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  prepare(crew, crew.goal(goalIds.signIn));
  const rendered = renderWithProviders(<CrewPage />, {
    path: `/team?goal=${goalIds.signIn}`,
    route: '/team',
    connection,
  });
  const call = vi.spyOn(rendered.connection.client, 'call');
  const lead = await findLead();
  return { ...rendered, call, crew, lead };
}

const anew = { goal: goalIds.signIn, anew: true };

describe('a new conversation for 駕駛員', () => {
  it('is what a lead that could not get ready offers first, with why', async () => {
    const { call, user, lead } = await open((crew, goal) => crew.delays.stuck(goal));
    const panel = within(lead).getByRole('status');
    expect(panel).toHaveTextContent('Claude Code 啟動後太久沒有準備好。');
    expect(panel).toHaveTextContent('3.6 GB');
    const buttons = within(panel)
      .getAllByRole('button')
      .map((button) => button.textContent);
    expect(buttons).toEqual(['開新對話接手', '再試一次']);

    await user.click(within(panel).getByRole('button', { name: '開新對話接手' }));
    expect(call).toHaveBeenCalledWith('crew.openGoal', anew);
    await waitFor(() => expect(lead).toHaveTextContent('開了新對話接手'));
    expect(within(lead).queryByRole('button', { name: '開新對話接手' })).toBeNull();
  });

  it('is asked about first from the goal’s menu', async () => {
    const { call, user, lead } = await open((_, goal) => {
      goal.record = { bytes: 620e6, limit: 1e9 };
    });
    expect(lead).toHaveTextContent('620 MB');
    await user.click(within(lead).getByRole('button', { name: '目標選項' }));
    await user.click(await screen.findByRole('menuitem', { name: '開新對話接手…' }));
    const dialog = await screen.findByRole('alertdialog', { name: '開新對話接手？' });
    expect(dialog).toHaveTextContent('舊對話的紀錄會保留');
    expect(dialog).toHaveTextContent('620 MB');
    expect(call).not.toHaveBeenCalledWith('crew.openGoal', anew);

    await user.click(within(dialog).getByRole('button', { name: '開新對話' }));
    expect(call).toHaveBeenCalledWith('crew.openGoal', anew);
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  });
});
