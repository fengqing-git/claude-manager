import { act, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { addDraftImages, readDraft, setDraftText } from '@/features/claudeChat/draft/draftStore';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import type { TeamJob } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { steerDraftKey } from '../steer/useSteerSend';
import { setCardVisible, useSeenStore } from './seen';
import { useTeamAttention } from './useTeamAttention';

function Watcher() {
  useTeamAttention();
  return null;
}

beforeEach(() => {
  useSeenStore.setState({ seen: new Set(), visible: {}, isBoardOpen: false });
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
});

describe('a deleted task', () => {
  it('takes its reminder, everything seen of it and what was being written to it along', async () => {
    URL.revokeObjectURL = vi.fn();
    setDraftText(steerDraftKey('t3q9b'), '還有一件事');
    addDraftImages(steerDraftKey('t3q9b'), [
      { id: 'p1', ext: 'png', file: new Blob(['x'], { type: 'image/png' }), preview: 'blob:shot' },
    ]);
    setDraftText(steerDraftKey('t1kept'), '另一個任務的');
    const connection = createMockConnection({ live: false, latency: 0 });
    const badge = vi.spyOn(connection.host, 'setBadgeCount');
    const { queryClient, unmount } = renderWithProviders(<Watcher />, { connection });
    await waitFor(() => expect(badge).toHaveBeenCalledWith(null));
    expect(useSeenStore.getState().seen.has('t3q9b:done')).toBe(true);
    setCardVisible('t3q9b', true);
    act(() => {
      queryClient.setQueryData<TeamJob[]>(queryKeys.teamJobs, (jobs) =>
        jobs?.map((job) => (job.id === 't7k2a' ? { ...job, state: 'done' } : job)),
      );
    });
    expect(
      await screen.findByText('Personal 交回了「修正登入頁的表單驗證」，待驗收'),
    ).toBeInTheDocument();

    await act(() =>
      connection.client.call('team.delete', {
        jobs: ['t7k2a', 't3q9b'],
        cancel: true,
        clean: false,
        force: false,
      }),
    );
    await waitFor(() =>
      expect(screen.queryByText('Personal 交回了「修正登入頁的表單驗證」，待驗收')).toBeNull(),
    );
    const { seen, visible } = useSeenStore.getState();
    expect([...seen].some((key) => key.startsWith('t3q9b:'))).toBe(false);
    expect(visible).not.toHaveProperty('t3q9b');
    // The draft goes, and its photo's preview is let go.
    expect(readDraft(steerDraftKey('t3q9b'))).toEqual({ text: '', images: [] });
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:shot');
    expect(readDraft(steerDraftKey('t1kept')).text).toBe('另一個任務的');
    unmount();
  });
});
