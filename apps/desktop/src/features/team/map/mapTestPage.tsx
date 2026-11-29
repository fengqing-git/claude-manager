// The task map as a page shows it, for the map's own tests: every task, a task opened on the board.
import { useNavigate } from '@tanstack/react-router';
import { useTeamJobs } from '@/ipc/queries';
import { TeamMapView } from './TeamMapView';

export function MapTestPage() {
  const { data: jobs } = useTeamJobs();
  const navigate = useNavigate();
  if (!jobs) return null;
  return (
    <TeamMapView
      jobs={jobs}
      onOpenJob={(job) =>
        void navigate({ to: '/team', search: (previous) => ({ ...previous, tab: 'board', job }) })
      }
    />
  );
}
