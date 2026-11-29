import type { TeamJob } from '@/ipc/types';
import type { TeamsSearchInput } from './teamsSearch';

/** Where a task opens on the 協作 page: its own team's board, the task picked. */
export function taskSearch(job: Pick<TeamJob, 'id' | 'place'>): TeamsSearchInput {
  return {
    ...(job.place?.team ? { team: job.place.team } : {}),
    tab: 'board',
    job: job.id,
  };
}
