// The role-based teams' events in the query cache (docs/role-teams.md). Each carries a whole
// entity, so a repeated one changes nothing. A list not read yet is read afresh instead, and a
// read in flight is dropped rather than let it land over what an event just said.
import type { QueryClient, QueryKey } from '@tanstack/react-query';
import { removeBy, upsertBy } from './events';
import { queryKeys } from './queryKeys';
import type { JobActivity } from './teamsQueries';
import type {
  DaemonEvent,
  Team,
  TeamActivity,
  TeamActivityPage,
  TeamGoal,
  TeamGoalMatrix,
  TeamHandoffView,
  TeamIntegration,
  TeamJob,
  TeamSuggestion,
} from './types';

export type TeamsEventName =
  | 'teams.changed'
  | 'teams.removed'
  | 'teams.memory'
  | 'teams.workers'
  | 'teams.activity'
  | 'teams.goal'
  | 'teams.profiles'
  | 'teams.suggestion'
  | 'teams.integration'
  | 'teams.goalMatrix'
  | 'team.handoff';

export type TeamsEvent = Extract<DaemonEvent, { event: TeamsEventName }>;

/** Most activity lines kept per team once read; older ones are read again when scrolled to. */
const KEPT_ACTIVITY = 500;

/** Every team cache, each read again after a reconnect: an event may have been missed. */
const TEAMS_ROOTS: readonly QueryKey[] = [
  queryKeys.teams,
  queryKeys.teamWorkers,
  ['teamGoals'],
  ['teamMemory'],
  ['teamActivity'],
  ['teamJobActivity'],
  ['teamHandoff'],
  ['teamJobHistory'],
  ['teamRelated'],
  ['teamsProjects'],
  ['teamsReviewPolicy'],
  queryKeys.teamProfiles,
  ['teamSuggestions'],
  ['teamIntegrations'],
  ['teamGoalMatrices'],
  ['teamOutcomes'],
];

export function invalidateTeams(client: QueryClient): void {
  for (const queryKey of TEAMS_ROOTS) void client.invalidateQueries({ queryKey });
}

/**
 * Changes a list the event names a member of: read afresh when it was not read yet, else in
 * place, with any read in flight dropped so it cannot bring back what the event replaced.
 */
function changeList<T>(client: QueryClient, key: QueryKey, change: (list: T[]) => T[]): void {
  if (client.getQueryData(key) === undefined) {
    void client.invalidateQueries({ queryKey: key });
    return;
  }
  void client.cancelQueries({ queryKey: key }, { revert: false });
  client.setQueryData<T[]>(key, (list) => (list ? change(list) : list));
}

/** What phase 2 keeps on a task that its history also records. */
function flowOf(job: TeamJob | undefined): string {
  const place = job?.place;
  return [
    place?.review?.round,
    place?.review?.verdict,
    place?.review?.job,
    place?.merge?.state,
    place?.escalation?.level,
  ].join('/');
}

const ENDED: ReadonlySet<string> = new Set(['done', 'failed', 'cancelled']);

/**
 * A task ended, or went to another member past an escalation: the records (成績) it may have
 * added to are read again where they show (docs/team-dispatch.md〈成績〉; no event says so).
 */
function followOutcomes(client: QueryClient, previous: TeamJob | undefined, next: TeamJob): void {
  if (!previous || !next.place?.team) return;
  const hasEnded = ENDED.has(next.state) && !ENDED.has(previous.state);
  const isEscalated =
    (next.place.escalation?.level ?? 0) > (previous.place?.escalation?.level ?? 0);
  if (!hasEnded && !isEscalated) return;
  void client.invalidateQueries({ queryKey: queryKeys.teamOutcomes(next.place.team) });
}

/** A task changed: what is read about who works on it is read again when that changed. */
export function followTeamJob(
  client: QueryClient,
  previous: TeamJob | undefined,
  next: TeamJob,
): void {
  if (!next.place) return;
  followOutcomes(client, previous, next);
  const isNewHands =
    previous === undefined ||
    previous.helper !== next.helper ||
    previous.agent !== next.agent ||
    previous.state !== next.state ||
    (previous.place?.handovers ?? 0) !== (next.place.handovers ?? 0);
  if (!isNewHands) {
    // A review's verdict, a merge or an escalation adds to its history while it keeps its hands.
    if (flowOf(previous) !== flowOf(next)) {
      void client.invalidateQueries({ queryKey: queryKeys.teamJobHistory(next.id) });
    }
    return;
  }
  void client.invalidateQueries({ queryKey: queryKeys.teamHandoff(next.id) });
  void client.invalidateQueries({ queryKey: queryKeys.teamRelated(next.id) });
  void client.invalidateQueries({ queryKey: queryKeys.teamJobHistory(next.id) });
}

/** An integration branch is one goal's in one repository. */
const integrationKey = (integration: TeamIntegration) =>
  `${integration.goal}\n${integration.repository}`;

/** A goal has one matrix. */
const byGoal = (matrix: TeamGoalMatrix) => matrix.goal;

function forgetTeam(client: QueryClient, team: string): void {
  for (const key of [
    queryKeys.teamGoals(team),
    queryKeys.teamMemory(team),
    queryKeys.teamActivity(team),
    ['teamJobActivity', team],
    queryKeys.teamsProjects(team),
    queryKeys.teamsReviewPolicy(team),
    queryKeys.teamSuggestions(team),
    queryKeys.teamIntegrations(team),
    queryKeys.teamGoalMatrices(team),
    queryKeys.teamOutcomes(team),
    ['teamRoleImage', team],
  ]) {
    client.removeQueries({ queryKey: key });
  }
  const jobs = client.getQueryData<TeamJob[]>(queryKeys.teamJobs);
  const gone = (jobs ?? []).filter((job) => job.place?.team === team).map((job) => job.id);
  if (gone.length === 0) return;
  void client.cancelQueries({ queryKey: queryKeys.teamJobs }, { revert: false });
  client.setQueryData<TeamJob[]>(queryKeys.teamJobs, (list) =>
    list?.filter((job) => !gone.includes(job.id)),
  );
  for (const job of gone) {
    client.removeQueries({ queryKey: queryKeys.teamHandoff(job) });
    client.removeQueries({ queryKey: queryKeys.teamJobHistory(job) });
    client.removeQueries({ queryKey: queryKeys.teamRelated(job) });
    client.removeQueries({ queryKey: queryKeys.teamReport(job) });
  }
}

/** New feed lines join the story of each task they are about that was read. */
function addJobActivity(client: QueryClient, team: string, added: readonly TeamActivity[]): void {
  for (const [key, story] of client.getQueriesData<JobActivity>({
    queryKey: ['teamJobActivity', team],
  })) {
    const mine = added.filter((entry) => entry.job === key[2]);
    if (mine.length === 0) continue;
    if (story === undefined) {
      void client.invalidateQueries({ queryKey: key, exact: true });
      continue;
    }
    void client.cancelQueries({ queryKey: key, exact: true }, { revert: false });
    const known = new Set(story.entries.map((entry) => entry.seq));
    client.setQueryData<JobActivity>(key, {
      ...story,
      entries: [...story.entries, ...mine.filter((entry) => !known.has(entry.seq))],
    });
  }
}

export function applyTeamsEvent(client: QueryClient, event: TeamsEvent): void {
  switch (event.event) {
    case 'teams.changed':
      changeList<Team>(client, queryKeys.teams, (list) =>
        upsertBy(list, event.data, (team) => team.id),
      );
      return;
    case 'teams.removed':
      changeList<Team>(
        client,
        queryKeys.teams,
        (list) => removeBy(list, event.data.id, (team) => team.id) ?? list,
      );
      forgetTeam(client, event.data.id);
      return;
    case 'teams.memory':
      void client.cancelQueries(
        { queryKey: queryKeys.teamMemory(event.data.team) },
        { revert: false },
      );
      client.setQueryData(queryKeys.teamMemory(event.data.team), event.data);
      return;
    case 'teams.workers':
      void client.cancelQueries({ queryKey: queryKeys.teamWorkers }, { revert: false });
      client.setQueryData(queryKeys.teamWorkers, event.data);
      return;
    case 'teams.activity': {
      addJobActivity(client, event.data.team, event.data.entries);
      const key = queryKeys.teamActivity(event.data.team);
      if (client.getQueryData(key) === undefined) {
        void client.invalidateQueries({ queryKey: key });
        return;
      }
      void client.cancelQueries({ queryKey: key }, { revert: false });
      client.setQueryData<TeamActivityPage>(key, (page) => {
        if (!page) return page;
        const known = new Set(page.entries.map((entry) => entry.seq));
        const entries = [
          ...page.entries,
          ...event.data.entries.filter((entry) => !known.has(entry.seq)),
        ];
        const kept = entries.slice(-KEPT_ACTIVITY);
        return {
          ...page,
          entries: kept,
          hasEarlier: page.hasEarlier || kept.length < entries.length,
        };
      });
      return;
    }
    case 'teams.goal':
      changeList<TeamGoal>(client, queryKeys.teamGoals(event.data.team), (list) =>
        upsertBy(list, event.data, (goal) => goal.id),
      );
      return;
    case 'teams.profiles':
      void client.cancelQueries({ queryKey: queryKeys.teamProfiles }, { revert: false });
      client.setQueryData(queryKeys.teamProfiles, event.data);
      return;
    case 'teams.suggestion':
      changeList<TeamSuggestion>(client, queryKeys.teamSuggestions(event.data.team), (list) =>
        upsertBy(list, event.data, (card) => card.id),
      );
      return;
    case 'teams.integration': {
      // One branch whole, by its goal and repository; a daemon that sends it knows the method,
      // so a list read as missing (an older daemon before) becomes this one.
      const key = queryKeys.teamIntegrations(event.data.team);
      const known = client.getQueryData<TeamIntegration[] | null>(key);
      if (known === undefined) {
        void client.invalidateQueries({ queryKey: key });
        return;
      }
      void client.cancelQueries({ queryKey: key }, { revert: false });
      client.setQueryData<TeamIntegration[] | null>(key, (list) =>
        upsertBy(list ?? [], event.data, integrationKey),
      );
      return;
    }
    case 'teams.goalMatrix': {
      // One goal's matrix whole; with no cells it was removed. A daemon that sends it knows the
      // method, so a list read as missing becomes this one.
      const key = queryKeys.teamGoalMatrices(event.data.team);
      const known = client.getQueryData<TeamGoalMatrix[] | null>(key);
      if (known === undefined) {
        void client.invalidateQueries({ queryKey: key });
        return;
      }
      void client.cancelQueries({ queryKey: key }, { revert: false });
      client.setQueryData<TeamGoalMatrix[] | null>(key, (list) => {
        const rest = (list ?? []).filter((one) => one.goal !== event.data.goal);
        return event.data.cells.length === 0 ? rest : upsertBy(list ?? [], event.data, byGoal);
      });
      return;
    }
    case 'team.handoff': {
      const key = queryKeys.teamHandoff(event.data.job);
      if (client.getQueryData(key) === undefined) {
        void client.invalidateQueries({ queryKey: key });
        return;
      }
      void client.cancelQueries({ queryKey: key }, { revert: false });
      client.setQueryData<TeamHandoffView>(key, (view) =>
        view ? { ...view, handoff: event.data } : view,
      );
      return;
    }
  }
}
