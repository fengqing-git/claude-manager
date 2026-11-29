import { useTeamJobs } from '@/ipc/queries';
import { unseenCount, useSeenStore } from './seen';

/** Tasks that ended since the person last looked at them. */
export function useUnseenCount(): number {
  const { data: jobs } = useTeamJobs();
  const seen = useSeenStore((state) => state.seen);
  return jobs ? unseenCount(jobs, seen) : 0;
}
