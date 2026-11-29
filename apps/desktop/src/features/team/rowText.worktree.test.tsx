import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { TeamJob } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useOutcomeLine } from './rowText';

const waiting = (id: string, ahead: number): TeamJob => ({
  id,
  leader: ids.work,
  number: 4,
  priority: 'normal',
  rank: 0,
  folder: '/repo',
  helper: ids.personal,
  helperName: 'Personal',
  title: id,
  state: 'starting',
  branch: '',
  worktree: '',
  noteKind: 'worktree_queued',
  worktreeQueue: { reason: 'repository', ahead },
  createdAt: '2026-11-25T08:00:00Z',
  updatedAt: '2026-11-25T08:00:00Z',
});

function Line({ job }: { job: TeamJob }) {
  const line = useOutcomeLine(job);
  return (
    <li aria-label={job.id} data-tone={line.tone}>
      {line.text}
    </li>
  );
}

describe('a task waiting for its turn to make its worktree', () => {
  it('says it is queued, and how many go before it', async () => {
    const { unmount } = renderWithProviders(
      <ul>
        <Line job={waiting('next', 0)} />
        <Line job={waiting('third', 2)} />
        <Line job={{ ...waiting('making', 0), noteKind: 'starting', worktreeQueue: undefined }} />
      </ul>,
    );
    const line = (id: string) =>
      within(screen.getByRole('list')).getByRole('listitem', { name: id });
    expect(await screen.findByText('排隊中 · 下一個建立工作樹')).toBeVisible();
    expect(line('third').textContent).toBe('排隊中 · 前面還有 2 個');
    expect(line('third').dataset.tone).toBe('quiet');
    expect(line('making').textContent).toBe('準備中…');
    unmount();
  });
});
