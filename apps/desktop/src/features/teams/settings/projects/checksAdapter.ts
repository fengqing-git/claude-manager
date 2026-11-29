// The team's 驗收指令 and 喚醒政策 (owner's decision 4: they belong to the team), read and set
// with `teams.projects`／`teams.setProject`／`teams.reviewPolicy`／`teams.setReviewPolicy`.
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { LEAD_ROLE } from '@/features/teams/roles/roleName';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceId, Team, TeamCheckDef, TeamsProject, TeamsReviewPolicy } from '@/ipc/types';

// The daemon's limits (cm-proto `team_checks`).
export const MAX_COMMAND_BYTES = 4096;
export const DEFAULT_TIMEOUT_MINUTES = 10;
export const MAX_TIMEOUT_MINUTES = 120;
export const MAX_CHECK_ROUNDS = 10;
export const MAX_DIGEST_TASKS = 100;

/** The waits offered for routine reviews, in minutes; 0 sends each at once. */
const DIGEST_PRESETS: readonly number[] = [0, 5, 10, 15, 30, 60, 120, 240, 480, 1440];

export function digestChoices(current: number): number[] {
  return [...new Set([...DIGEST_PRESETS, current])].sort((a, b) => a - b);
}

/**
 * The account a folder is shared with first, as the team's conversations start there: the one
 * the team came from, else 監工's first account.
 */
export function checksHolder(team: Team): InstanceId | null {
  if (team.fromAccount) return team.fromAccount;
  const lead = team.roles.find((role) => role.id === LEAD_ROLE);
  for (const member of lead?.members ?? []) {
    if ('account' in member.worker) return member.worker.account;
  }
  return null;
}

/** A path inside another, or the same one, whichever separator the computer uses. */
function isWithin(path: string, root: string): boolean {
  const trimmed = root.replace(/[\\/]+$/, '');
  return path === trimmed || path.startsWith(`${trimmed}/`) || path.startsWith(`${trimmed}\\`);
}

/**
 * A folder's check: the daemon keeps it on the repository the folder is in, so the innermost
 * kept folder that holds it.
 */
export function projectOf(
  projects: readonly TeamsProject[] | undefined,
  folder: string,
): TeamsProject | undefined {
  return (projects ?? [])
    .filter((project) => isWithin(folder, project.folder))
    .sort((first, second) => second.folder.length - first.folder.length)[0];
}

/** The waits offered for one check run, in minutes. */
const TIMEOUT_PRESETS: readonly number[] = [1, 2, 3, 5, 10, 15, 20, 30, 45, 60, 90, 120];

export function timeoutChoices(current: number): number[] {
  return [...new Set([...TIMEOUT_PRESETS, current])].sort((a, b) => a - b);
}

/** How many routine reviews may gather before 監工 hears of them together. */
const TASK_PRESETS: readonly number[] = [1, 2, 3, 5, 8, 10, 15, 20, 30, 50, 100];

export function digestTaskChoices(current: number): number[] {
  return [...new Set([...TASK_PRESETS, current])].sort((a, b) => a - b);
}

const keys = {
  projects: queryKeys.teamsProjects,
  policy: queryKeys.teamsReviewPolicy,
};

/** The check of each of the team's folders; folders with none are left out. */
export function useTeamChecks(team: Team) {
  const daemon = useDaemon();
  return useQuery({
    queryKey: keys.projects(team.id),
    queryFn: () => daemon.call('teams.projects', { team: team.id }),
    staleTime: 0,
  });
}

export function useWakePolicy(team: Team) {
  const daemon = useDaemon();
  return useQuery({
    queryKey: keys.policy(team.id),
    queryFn: () => daemon.call('teams.reviewPolicy', { team: team.id }),
    staleTime: 0,
  });
}

export function useSetCheck(team: Team) {
  const daemon = useDaemon();
  const queryClient = useQueryClient();
  return useMutation({
    // `teams.setProject` patches: only what is given changes, so a time limit set while a step
    // is on its way never sends the command back as it was.
    mutationFn: (change: { folder: string; checkCommand?: string; checkTimeoutMinutes?: number }) =>
      daemon.call('teams.setProject', { team: team.id, ...change }),
    onSuccess: (project) => keepProject(queryClient, team, project),
  });
}

/** Writes a project the daemon answered with into the team's projects. */
function keepProject(
  queryClient: ReturnType<typeof useQueryClient>,
  team: Team,
  project: TeamsProject,
): void {
  queryClient.setQueryData<TeamsProject[]>(keys.projects(team.id), (list) => [
    ...(list ?? []).filter((other) => other.folder !== project.folder),
    project,
  ]);
}

/** Replaces a folder's whole check list (驗收清單); never sent with the single command. */
export function useSetCheckList(team: Team) {
  const daemon = useDaemon();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ folder, checks }: { folder: string; checks: TeamCheckDef[] }) =>
      daemon.call('teams.setProject', { team: team.id, folder, checks }),
    onSuccess: (project) => keepProject(queryClient, team, project),
  });
}

export function useSetWakePolicy(team: Team) {
  const daemon = useDaemon();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (
      change: Partial<Pick<TeamsReviewPolicy, 'checkRounds' | 'digestMinutes' | 'digestTasks'>>,
    ) => daemon.call('teams.setReviewPolicy', { team: team.id, ...change }),
    onSuccess: (policy) => queryClient.setQueryData(keys.policy(team.id), policy),
  });
}
