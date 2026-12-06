// Reading the project's dashboard (docs/crew.md): what its command printed last. No event says
// it changed, so it is read again while shown, every few seconds while the command runs.
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCrewProjects } from '@/ipc/crewQueries';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewDashboard, CrewDashboardStatus } from '@/ipc/types';
import { useRefusal } from '../useRefusal';

const CHECKING_EVERY_MS = 2_000;
const RESTING_EVERY_MS = 60_000;

/** Whether the project as the page has it runs a dashboard command; none, nothing is asked. */
function useHasCommand(project: string): boolean {
  const { data } = useCrewProjects();
  return Boolean(data?.find((each) => each.id === project)?.dashboardCommand);
}

function useDashboardQuery<T>(project: string, select: (dashboard: CrewDashboard) => T) {
  const client = useDaemon();
  const hasCommand = useHasCommand(project);
  const query = useQuery({
    queryKey: queryKeys.crewDashboard(project),
    queryFn: () => client.call('crew.dashboard', { project }),
    select,
    enabled: hasCommand,
    staleTime: 0,
    refetchInterval: (current) =>
      current.state.data?.isChecking ? CHECKING_EVERY_MS : RESTING_EVERY_MS,
    refetchIntervalInBackground: false,
  });
  // A command taken away leaves what was read before in the cache: it is not shown.
  return hasCommand ? query.data : undefined;
}

const whole = (dashboard: CrewDashboard) => dashboard;

/** The dashboard while the project has a command; `undefined` before it is read, or without one. */
export function useCrewDashboard(project: string): CrewDashboard | undefined {
  return useDashboardQuery(project, whole);
}

export interface DashboardStatus {
  status: CrewDashboardStatus;
  /** When the reading that said it was made. */
  readAt?: string;
}

const statusOf = (dashboard: CrewDashboard): DashboardStatus | undefined =>
  dashboard.hasCommand && dashboard.status
    ? { status: dashboard.status, ...(dashboard.readAt ? { readAt: dashboard.readAt } : {}) }
    : undefined;

/** What the dashboard's command said of the work as a whole, for what shows it elsewhere. */
export function useDashboardStatus(project: string): DashboardStatus | undefined {
  return useDashboardQuery(project, statusOf);
}

/** Runs the command now; the answer comes at once, saying that it runs. */
export function useRefreshDashboard(project: string) {
  const client = useQueryClient();
  const refuse = useRefusal();
  const mutation = useDaemonMutation('crew.dashboard', {
    onSuccess: (dashboard) =>
      client.setQueryData(queryKeys.crewDashboard(dashboard.project), dashboard),
    onError: refuse,
  });
  return {
    refresh: () => mutation.mutate({ project, refresh: true }),
    isPending: mutation.isPending,
  };
}
