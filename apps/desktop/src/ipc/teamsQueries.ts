// Reading the role-based teams (docs/role-teams.md); `teamsEvents.ts` keeps these current.
import { useQuery } from '@tanstack/react-query';
import { useDaemon } from './DaemonProvider';
import { toApiError } from './errors';
import { queryKeys } from './queryKeys';
import type { TeamActivity, TeamGoalMatrix, TeamIntegration, TeamOutcomeStat } from './types';

/** The daemon's largest activity page (`MAX_ACTIVITY_PAGE`). */
const ACTIVITY_PAGE = 200;
/** Pages read back for one task's lines before giving up on the oldest. */
const JOB_ACTIVITY_PAGES = 25;

/** One task's lines of the team's feed, oldest first; `isComplete` when they go back to its start. */
export type JobActivity = { entries: TeamActivity[]; isComplete: boolean };

/** Every team, in the order they were made. */
export function useTeams() {
  const client = useDaemon();
  return useQuery({ queryKey: queryKeys.teams, queryFn: () => client.call('teams.list', null) });
}

/** One team, from the list. */
export function useTeam(team: string) {
  const teams = useTeams();
  return { ...teams, data: teams.data?.find((candidate) => candidate.id === team) };
}

/** The team's goals (main conversations), newest first. */
export function useTeamGoals(team: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamGoals(team),
    queryFn: () => client.call('teams.goals', { team }),
  });
}

export function useTeamMemory(team: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamMemory(team),
    queryFn: () => client.call('teams.memory', { team }),
  });
}

/** Every member of every team as the scheduler sees it. */
export function useTeamWorkers() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamWorkers,
    queryFn: () => client.call('teams.workers', null),
  });
}

/**
 * Every account and agent with the strengths and cost the scheduler scores it by. A daemon from
 * before dispatch has no such list, so it is asked only once a team says how it routes
 * (`Team.dispatch`); without it, 陣容 shows the defaults.
 */
export function useTeamProfiles(isRouted = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamProfiles,
    queryFn: () => client.call('teams.profiles', null),
    enabled: isRouted,
    retry: false,
  });
}

/**
 * The team's open suggestion cards and those decided in the last 7 days, oldest first; asked
 * only of a daemon that routes work (`isRouted`: the team has `dispatch`).
 */
export function useTeamSuggestions(team: string, isRouted = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamSuggestions(team),
    queryFn: () => client.call('teams.suggestions', { team }),
    enabled: isRouted && team !== '',
    retry: false,
  });
}

/**
 * The team's goals' integration branches, each with its merge queue (docs/team-dispatch.md,
 * phase 2); `teams.integration` keeps each current. Null from a daemon that predates them, which
 * answers the method `invalid_request`: what shows them shows nothing then.
 */
export function useTeamIntegrations(team: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamIntegrations(team),
    queryFn: async (): Promise<TeamIntegration[] | null> => {
      try {
        return await client.call('teams.integrations', { team });
      } catch (error) {
        if (toApiError(error).code === 'invalid_request') return null;
        throw error;
      }
    },
    enabled: team !== '',
    retry: false,
  });
}

/**
 * The team's goals' acceptance matrices (驗收矩陣, docs/team-dispatch.md phase 3), each with its
 * latest results; `teams.goalMatrix` keeps each current. Null from a daemon that predates them.
 */
export function useTeamGoalMatrices(team: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamGoalMatrices(team),
    queryFn: async (): Promise<TeamGoalMatrix[] | null> => {
      try {
        return await client.call('teams.goalMatrices', { team });
      } catch (error) {
        if (toApiError(error).code === 'invalid_request') return null;
        throw error;
      }
    },
    enabled: team !== '',
    retry: false,
  });
}

/**
 * The records (成績) of the team's members, per model class and kind. No event keeps them: they
 * are read each time what shows them opens (`isShown`), and again when a task ends. Null from a
 * daemon that predates them.
 */
export function useTeamOutcomes(team: string, isShown = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamOutcomes(team),
    queryFn: async (): Promise<TeamOutcomeStat[] | null> => {
      try {
        return await client.call('teams.outcomes', { team });
      } catch (error) {
        if (toApiError(error).code === 'invalid_request') return null;
        throw error;
      }
    },
    enabled: isShown && team !== '',
    staleTime: 0,
    refetchOnMount: 'always',
    retry: false,
  });
}

/** The latest page of the team's activity feed; new lines are appended as they come. */
export function useTeamActivity(team: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamActivity(team),
    queryFn: () => client.call('teams.activity', { team }),
  });
}

/**
 * A task's own lines of the team's feed, read back page by page to when it was handed out (the
 * latest page alone misses an older task's story); new lines are added as they come.
 */
export function useJobActivity(team: string, job: string, since: string | undefined) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamJobActivity(team, job),
    enabled: since !== undefined,
    queryFn: async (): Promise<JobActivity> => {
      const start = Date.parse(since ?? '');
      const pages: TeamActivity[][] = [];
      let before: number | undefined;
      for (let read = 0; read < JOB_ACTIVITY_PAGES; read++) {
        const page = await client.call('teams.activity', { team, before, limit: ACTIVITY_PAGE });
        pages.unshift(page.entries.filter((entry) => entry.job === job));
        const first = page.entries[0];
        if (!page.hasEarlier || !first || Date.parse(first.at) < start) {
          return { entries: pages.flat(), isComplete: true };
        }
        before = first.seq;
      }
      return { entries: pages.flat(), isComplete: false };
    },
  });
}

/** Everything that happened to a task (`team.history`), read again when its hands change. */
export function useJobHistory(job: string, enabled = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamJobHistory(job),
    queryFn: () => client.call('team.history', { job }),
    enabled,
  });
}

/** A task's handoff pack with who worked on it; `team.handoff` updates the pack. */
export function useTeamHandoff(job: string, enabled = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamHandoff(job),
    queryFn: () => client.call('team.handoff', { job }),
    enabled,
  });
}

/** What touches a task (其他角色現在); read afresh each time it is shown. */
export function useTeamRelated(job: string, enabled = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamRelated(job),
    queryFn: () => client.call('team.related', { job }),
    enabled,
    staleTime: 0,
    refetchOnMount: 'always',
  });
}

/** A role's uploaded picture, read once per version. */
export function useTeamRoleImage(team: string, role: string, version: string | undefined) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.teamRoleImage(team, role, version ?? ''),
    queryFn: () => client.call('teams.roleImage', { team, role }),
    enabled: version !== undefined,
    staleTime: Number.POSITIVE_INFINITY,
  });
}
