// A goal page left open while the background service restarts asks for its lead again.
import { act, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { goalIds } from '@/ipc/mock/crew';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CrewPage } from './CrewPage';
import { crewMock, findLead } from './crewTestKit';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  dispose?.();
  dispose = null;
});

const idle = { state: 'idle', chat: undefined } as const;
const takeUp = { goal: goalIds.signIn };

describe('a goal page across a restart of the background service', () => {
  it('asks for the lead again', async () => {
    const { connection, crew } = crewMock();
    dispose = connection.dispose;
    crew.changeGoal(goalIds.signIn, idle);
    const call = vi.spyOn(connection.client, 'call');
    renderWithProviders(<CrewPage />, {
      path: `/team?goal=${goalIds.signIn}`,
      route: '/team',
      connection,
    });
    await findLead();
    const takeUps = () => call.mock.calls.filter(([method]) => method === 'crew.openGoal');
    await waitFor(() => expect(takeUps()).toHaveLength(1));
    expect(call).toHaveBeenCalledWith('crew.openGoal', takeUp);

    // The service goes down with the lead and comes back; the goal is idle again.
    act(() => connection.chatHosts.breakConnection(20));
    act(() => {
      crew.changeGoal(goalIds.signIn, idle);
    });
    await waitFor(() => expect(takeUps()).toHaveLength(2));
  });
});
