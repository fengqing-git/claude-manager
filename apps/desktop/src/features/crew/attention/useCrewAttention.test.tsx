import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ids } from '@/ipc/mock/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { crewMock } from '../crewTestKit';
import { useCrewAttention } from './useCrewAttention';
import { useNeedsYouCount } from './useNeedsYouCount';

let dispose: (() => void) | null = null;
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  dispose?.();
  dispose = null;
});

function Watcher() {
  useCrewAttention();
  return <output aria-label="count">{useNeedsYouCount()}</output>;
}

function open() {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  const badge = vi.spyOn(connection.host, 'setBadgeCount');
  return { ...renderWithProviders(<Watcher />, { connection }), connection, crew, badge };
}

const count = () => screen.findByLabelText('count');

const question = (id: string) => ({
  id,
  text: '要先做哪一個？',
  to: 'you' as const,
  at: new Date(Date.now() + 1000).toISOString(),
});

describe('reminders', () => {
  it('count what waits on the person, here and on the Dock', async () => {
    const { crew, badge } = open();
    await waitFor(async () => expect(await count()).toHaveTextContent('1'));
    expect(badge).toHaveBeenLastCalledWith(1);
    act(() => {
      crew.changeTask('t00001', { state: 'working', next: 'member' });
    });
    await waitFor(async () => expect(await count()).toHaveTextContent('0'));
    expect(badge).toHaveBeenLastCalledWith(null);
  });

  it('say once that a task asks, and lead to it', async () => {
    const { crew, user, router } = open();
    await count();
    const asks = () =>
      act(() => {
        crew.changeTask('t00004', { state: 'asking', next: 'you', question: question('q7') });
      });
    asks();
    expect(await screen.findByText('後端在「第三方登入」等你回答')).toBeInTheDocument();
    asks();
    expect(screen.getAllByText('後端在「第三方登入」等你回答')).toHaveLength(1);
    await user.click(screen.getByRole('button', { name: '查看' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/team'));
    expect(router.state.location.search).toMatchObject({ task: 't00004' });
  });

  it('say nothing of a task that is done or stopped for 駕駛員 to handle', async () => {
    const { crew } = open();
    await count();
    act(() => {
      crew.changeTask('t00004', { state: 'done', next: 'lead', outcome: 'succeeded' });
      crew.changeTask('t00003', { state: 'stopped', next: 'lead', stop: { reason: 'quiet' } });
    });
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(screen.queryByText(/第三方登入|登入狀態/)).toBeNull();
  });

  it('say that a member cannot work, not that it rests', async () => {
    const { crew } = open();
    await waitFor(async () => expect(await count()).toHaveTextContent('1'));
    act(() => crew.changeWorker(`account:${ids.personal}`, { state: 'resting' }));
    act(() =>
      crew.changeWorker(`account:${ids.personal}`, { state: 'unavailable', problem: 'signed_out' }),
    );
    expect(await screen.findByText('Personal 要重新登入')).toBeInTheDocument();
  });

  it('say quietly that 駕駛員 changed the handbook, and take it back', async () => {
    const { crew, connection, user } = open();
    await count();
    const [project] = await connection.client.call('crew.projects', null);
    if (!project) throw new Error('no project');
    act(() => {
      crew.runtime.emit({
        event: 'crew.handbook',
        data: { project: project.id, text: 'theirs', by: 'lead', before: 'mine' },
      });
    });
    expect(await screen.findByText(/駕駛員改了.*手冊/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '復原' }));
    await waitFor(async () => {
      const kept = await connection.client.call('crew.handbook', { project: project.id });
      expect(kept.text).toBe('mine');
    });
  });
});
