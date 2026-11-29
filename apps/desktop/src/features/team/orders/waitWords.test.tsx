import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { TeamJob, TeamWaiting } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useRestWords } from './waitWords';

const job = (id: string, waiting: TeamWaiting, patch: Partial<TeamJob> = {}): TeamJob => ({
  id,
  leader: ids.work,
  number: 3,
  priority: 'normal',
  rank: 0,
  folder: '/repo',
  helperName: '',
  title: id,
  state: 'queued',
  branch: '',
  worktree: '',
  createdAt: '2026-11-21T08:00:00Z',
  updatedAt: '2026-11-21T08:00:00Z',
  waiting,
  ...patch,
});

function Words({ jobs }: { jobs: TeamJob[] }) {
  const words = useRestWords();
  return (
    <ul>
      {jobs.map((each) => (
        <li key={each.id} aria-label={each.id}>
          <span>{words(each, 'short')}</span>
          <span>{words(each, 'full')}</span>
        </li>
      ))}
    </ul>
  );
}

const lines = (id: string) =>
  within(screen.getByRole('listitem', { name: id }))
    .getAllByText(/./)
    .map((element) => element.textContent);

describe('a task waiting for usage', () => {
  it('says whose window it waits for and when, or that its worker only takes no new tasks', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    // Personal is nearly full on its 5-hour window, Research reached its weekly limit.
    connection.scenarios.restWorkers();
    const quotas = await connection.client.call('team.quota', null);
    const until = (helper: string) => quotas.find((entry) => entry.helper === helper)?.until;
    const resting = (window: 'five_hour' | 'weekly', at: string | undefined): TeamWaiting => ({
      reason: 'worker_resting',
      rest: 'quota',
      window,
      ...(at ? { until: at } : {}),
    });
    const jobs = [
      job('nearly', resting('five_hour', until(ids.personal)), {
        helper: ids.personal,
        helperName: 'Personal',
      }),
      job('named', resting('weekly', until(ids.research)), {
        state: 'changes_requested',
        helper: ids.research,
        helperName: 'Research',
      }),
      // Open to anyone: the window and reset name the account it waits for.
      job('matched', resting('weekly', until(ids.research))),
      job('anyone', resting('five_hour', '2026-11-21T23:00:00Z')),
      // An older daemon says no window: the words stay as they were.
      job('older', { reason: 'worker_resting', rest: 'quota', until: until(ids.research) }),
    ];
    const { unmount } = renderWithProviders(<Words jobs={jobs} />, { connection });
    // Until the usage is read, a worker near its limit reads as one that reached it.
    await waitFor(() =>
      expect(lines('nearly')[0]).toBe('等有額度的協作對象（Personal 額度快用完）'),
    );
    expect(lines('nearly')).toEqual([
      '等有額度的協作對象（Personal 額度快用完）',
      expect.stringMatching(
        /^等有額度的協作對象：Personal 的 5 小時額度快用完，不接新任務，.+ 重置。$/,
      ),
    ]);
    expect(lines('named')).toEqual([
      expect.stringMatching(/^等 Research 的本週額度在 .+ 恢復$/),
      expect.stringMatching(/^等 Research 的本週額度在 .+ 恢復，之後會自動繼續。$/),
    ]);
    expect(lines('matched')[0]).toMatch(/^等 Research 的本週額度在 .+ 恢復$/);
    expect(lines('anyone')).toEqual([
      expect.stringMatching(/^等協作對象的 5 小時額度在 .+ 恢復$/),
      expect.stringMatching(/^能做它的協作對象 5 小時額度都用完了，.+ 恢復後會自動開始。$/),
    ]);
    expect(lines('older')[0]).toMatch(/^協作對象用量已達上限，.+ 後繼續$/);
    unmount();
    connection.dispose();
  });
});

describe('a task waiting for an account that takes nothing for now', () => {
  it('says whether its worker is signed out or out of room, with no time', async () => {
    const held = (rest: 'sign_in_ended' | 'connections_full' | 'memory_low'): TeamWaiting => ({
      reason: 'worker_resting',
      rest,
    });
    const jobs = [
      job('signedOut', held('sign_in_ended'), { helper: ids.personal, helperName: 'Personal' }),
      job('signedOutAnyone', held('sign_in_ended')),
      job('full', held('connections_full'), { helper: ids.personal, helperName: 'Personal' }),
      job('fullAnyone', held('connections_full')),
      job('memory', held('memory_low'), { helper: ids.personal, helperName: 'Personal' }),
      job('memoryAnyone', held('memory_low')),
    ];
    const { unmount } = renderWithProviders(<Words jobs={jobs} />);
    await waitFor(() => expect(lines('signedOut')[0]).toBe('Personal 已登出，等它重新登入'));
    expect(lines('signedOut')[1]).toBe(
      'Personal 裡的 Claude Code 已登出。在 Personal 的終端機重新登入（/login）後，任務會自動開始。',
    );
    expect(lines('signedOutAnyone')[0]).toBe('協作對象已登出，等有人重新登入');
    expect(lines('full')).toEqual([
      'Personal 的工具連線開太多，等有空位',
      'Personal 的對話開了太多工具連線，新的對話可能拿不到工具。等一些連線關閉後任務會自動開始；關掉 Personal 的幾個對話會快一點。',
    ]);
    expect(lines('fullAnyone')[0]).toBe('協作對象的工具連線開太多，等有空位');
    expect(lines('memory')).toEqual([
      'Personal 的沙箱記憶體不足，等有空間',
      'Personal 的沙箱剩下的記憶體不夠再開一段對話。等 Personal 的對話結束、空出記憶體後，任務會自動開始。想同時跑更多，可以在 Personal 的設定 › 沙箱 › 資源調高記憶體上限，下次啟動 Personal 時生效。',
    ]);
    expect(lines('memoryAnyone')[0]).toBe('協作對象的沙箱記憶體不足，等有空間');
    unmount();
  });
});
