// What the 協作 page keeps in step with its tasks without drawing anything, apart from the page
// so a task's every change does not draw the whole page again.
import { useEffect } from 'react';
import { isNoteworthy, markSeen } from '@/features/team/attention/seen';
import { useTeamJobs } from '@/ipc/queries';
import { useTeamsNav } from './useTeamsNav';

/** While the board shows a team, how each of its tasks ended counts as seen. */
export function SeenOnBoard({ team }: { team: string }) {
  const { data: jobs } = useTeamJobs();
  useEffect(() => {
    if (!jobs) return;
    markSeen(jobs.filter((job) => job.place?.team === team && isNoteworthy(job.state)));
  }, [jobs, team]);
  return null;
}

/**
 * A task named in the address shows in its own team: a link that names another team, or none,
 * moves the page there, so the task's roles and members are its team's.
 */
export function TaskTeam({ job, team }: { job: string | undefined; team: string }) {
  const { data: jobs } = useTeamJobs();
  const go = useTeamsNav();
  const owner = job ? jobs?.find((one) => one.id === job)?.place?.team : undefined;
  useEffect(() => {
    if (owner && owner !== team) go({ team: owner });
  }, [owner, team, go]);
  return null;
}
