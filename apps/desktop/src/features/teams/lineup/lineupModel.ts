// 陣容 as data: what each member card shows, the choices its popover offers, what a role is doing
// now, and who may still join a role. No React here: the lanes read these.
import { EFFORTS, MORE_MODELS, modelLabel } from '@/features/claudeChat/modelCatalog';
import { isQuotaWait } from '@/features/team/quotaModel';
import type {
  AgentOptions,
  EndTeamRest,
  HostAgent,
  InstanceView,
  Team,
  TeamActivity,
  TeamGoal,
  TeamHandoverCause,
  TeamJob,
  TeamJobState,
  TeamMember,
  TeamMemberRef,
  TeamRole,
  TeamWorkerRest,
  TeamWorkerView,
} from '@/ipc/types';
import { isEnded, isLegacy, isRunning } from '../model/teamJobs';
import { jobWorkerKey, workerKey } from '../model/workers';
import { LEAD_ROLE } from '../roles/roleName';
import { quotaOf } from '../settings/members/memberModel';
import { ROLE_MODELS } from '../settings/roles/roleLine';

/** A new member's concurrency: an account as the old capacity counted it, an agent one at once. */
export const FIRST_CONCURRENCY = { account: 2, agent: 1 } as const;

/** Weekly usage at or above this reads as nearly spent on the card's underline. */
export const HIGH_WEEKLY_PERCENT = 85;

/** Concurrency up to this shows as squares; more shows as a count. */
export const MAX_SLOTS = 4;

const LEVELS: Readonly<Record<string, number>> = {
  minimal: 1,
  low: 1,
  medium: 2,
  high: 3,
  xhigh: 4,
  max: 5,
  ultra: 5,
};

/** How many of the card's five bars an effort lights; 0 for one the app has no words for. */
export function effortLevel(effort: string): number {
  return LEVELS[effort] ?? 0;
}

/**
 * Whether a role's default model and effort reach this member: they are Claude Code's, so
 * accounts and Claude Code agents take them, other agents keep their own.
 */
export function takesRoleChoices(worker: TeamMemberRef, agent: HostAgent | undefined): boolean {
  return 'account' in worker || agent?.kind === 'claude_code';
}

export interface Shown {
  value: string;
  /** The member's own setting in this role, not one it follows. */
  isOwn: boolean;
}

export interface SeatChoices {
  model: Shown | null;
  effort: Shown | null;
}

/**
 * The model and effort a member's runs in this role start on, as far as the role knows: its own
 * setting first, then the role's default, then the agent's own. A task's own pick comes between
 * the member's and the role's, so 「跟角色」 means only that the member sets none.
 */
export function seatChoices(
  member: Pick<TeamMember, 'worker' | 'model' | 'effort'>,
  role: Pick<TeamRole, 'model' | 'effort'>,
  agent: HostAgent | undefined,
): SeatChoices {
  const takesRole = takesRoleChoices(member.worker, agent);
  const isAgent = 'agent' in member.worker;
  const pick = (
    own: string | undefined,
    ofRole: string | undefined,
    ofAgent: string | undefined,
  ): Shown | null => {
    if (own) return { value: own, isOwn: true };
    if (takesRole && ofRole) return { value: ofRole, isOwn: false };
    if (isAgent && ofAgent) return { value: ofAgent, isOwn: false };
    return null;
  };
  return {
    model: pick(member.model, role.model, agent?.model),
    effort: pick(member.effort, role.effort, agent?.effort),
  };
}

/** A model's name: an agent's own label once read, else the catalog's, else the id. */
export function choiceLabel(model: string, options?: AgentOptions): string {
  const own = options?.models.find((one) => one.id === model)?.label;
  return own ?? modelLabel(model, ROLE_MODELS);
}

export interface ModelOption {
  value: string;
  label: string;
  /** The efforts it takes, lowest first; empty when it takes none. */
  efforts: readonly string[];
}

/** What the member popover may offer for a model and effort. */
export type ChoiceSet =
  | { kind: 'claude'; main: ModelOption[]; more: ModelOption[] }
  | { kind: 'agent'; models: ModelOption[]; fallback: ModelOption | null }
  | { kind: 'none'; reason: 'loading' | 'unreadable' | 'empty' | 'missing'; problem?: string };

const isMore = (value: string) => MORE_MODELS.some((model) => model.value === value);

/**
 * The choices for a member: an account takes Claude Code's models and efforts, the same list the
 * daemon checks; an agent — a Claude Code agent included — takes what it said it offers, and one
 * that offers nothing, cannot be asked, or is no longer on this computer gets none.
 */
export function choiceSet(
  worker: TeamMemberRef,
  agent: HostAgent | undefined,
  options: { data?: AgentOptions; isPending: boolean },
  /** The computer's agents have been read, so one missing from them is gone, not loading. */
  areAgentsKnown = true,
): ChoiceSet {
  if ('account' in worker) {
    const all = ROLE_MODELS.map((model) => ({
      value: model.value,
      label: model.name,
      efforts: EFFORTS,
    }));
    return {
      kind: 'claude',
      main: all.filter((model) => !isMore(model.value)),
      more: all.filter((model) => isMore(model.value)),
    };
  }
  if (!agent) return { kind: 'none', reason: areAgentsKnown ? 'missing' : 'loading' };
  if (options.isPending && !options.data) return { kind: 'none', reason: 'loading' };
  const data = options.data;
  if (!data || data.problem) {
    return {
      kind: 'none',
      reason: 'unreadable',
      ...(data?.problem ? { problem: data.problem } : {}),
    };
  }
  if (data.models.length === 0) return { kind: 'none', reason: 'empty' };
  const models = data.models.map((model) => ({
    value: model.id,
    label: model.label,
    efforts: model.efforts,
  }));
  const fallback =
    models.find((model) => model.value === agent?.model) ??
    models[data.models.findIndex((model) => model.isDefault)] ??
    null;
  return { kind: 'agent', models, fallback };
}

/** The efforts the popover offers once `model` is the model in use; Claude Code's for accounts. */
export function effortsFor(set: ChoiceSet, model: string | null): readonly string[] {
  if (set.kind === 'claude') return EFFORTS;
  if (set.kind === 'none') return [];
  const chosen = set.models.find((one) => one.value === model) ?? set.fallback;
  return chosen?.efforts ?? [];
}

export type SeatState = 'working' | 'idle' | 'resting' | 'paused' | 'problem';

/** How a member stands for its card's ring: paused or resting win over running. */
export function seatStateOf(
  view: TeamWorkerView | undefined,
  running: number,
  rest?: Rest,
): SeatState {
  // The scheduler's own word on why it takes nothing new comes first; its rest just ended
  // (`team.endRest`) ends a rest the member view may still name.
  if (rest !== undefined) {
    if (rest === null) {
      if (view?.state === 'resting') return running > 0 ? 'working' : 'idle';
    } else if (rest.reason === 'held') return 'paused';
    else if (isHold(rest)) return 'problem';
    else return 'resting';
  }
  switch (view?.state) {
    case 'held':
      return 'paused';
    case 'five_hour_limit':
    case 'weekly_limit':
    case 'resting':
      return 'resting';
    case 'signed_out':
    case 'unavailable':
      return 'problem';
    default:
      return running > 0 ? 'working' : 'idle';
  }
}

/**
 * A member's rest as the scheduler reports it (`team.rests`): the rest, `null` when the rests
 * are known and it has none, `undefined` while they are not read.
 */
export type Rest = TeamWorkerRest | null | undefined;

/** Held with no end in sight: signed out, short of memory, or out of room for tool connections. */
export function isHold(rest: Pick<TeamWorkerRest, 'reason'>): boolean {
  return (
    rest.reason === 'sign_in_ended' ||
    rest.reason === 'memory_low' ||
    rest.reason === 'connections_full'
  );
}

/** A usage limit or failed starts may be over sooner than it said: a person may try now. */
export function canEndRest(rest: Pick<TeamWorkerRest, 'reason'>): boolean {
  return rest.reason === 'quota' || rest.reason === 'start_failures';
}

/** The worker's rest still under way at `now`. */
export function restOf(
  rests: readonly TeamWorkerRest[] | undefined,
  worker: TeamMemberRef,
  now: number,
): Rest {
  if (!rests) return undefined;
  return (
    rests.find(
      (rest) =>
        ('account' in worker ? rest.helper === worker.account : rest.agent === worker.agent) &&
        (rest.until === undefined || Date.parse(rest.until) > now),
    ) ?? null
  );
}

/** `team.endRest` names the account or the agent. */
export function endRestOf(worker: TeamMemberRef): EndTeamRest {
  return 'account' in worker ? { helper: worker.account } : { agent: worker.agent };
}

/** This assignment's work running now, the fresher of the team's word and the scheduler's. */
export function runningOf(
  member: Pick<TeamMember, 'running'>,
  view: TeamWorkerView | undefined,
  team: string,
  role: string,
): number {
  const assigned = view?.assignments.find((one) => one.team === team && one.role === role);
  return Math.max(member.running, assigned?.running ?? 0);
}

export interface Slots {
  /** Squares, one per task it may run here; a count past `MAX_SLOTS`. */
  kind: 'squares' | 'count';
  total: number;
  lit: number;
}

export function slotsOf(concurrency: number, running: number): Slots {
  const total = Math.max(1, concurrency);
  return {
    kind: total <= MAX_SLOTS ? 'squares' : 'count',
    total,
    lit: Math.min(Math.max(0, running), total),
  };
}

export interface WeeklyUse {
  percent: number;
  isHigh: boolean;
  /** An agent's usage as dispatch estimates it from the limits it hit lately. */
  isEstimate?: boolean;
}

/** The card's underline: an account's weekly usage, once read; agents have none. */
export function weeklyUseOf(view: TeamWorkerView | undefined, now: number): WeeklyUse | null {
  if (view?.kind !== 'account') return null;
  const meter = quotaOf(view, 'weekly', now);
  if (meter.percent === null) return null;
  return {
    percent: meter.percent,
    isHigh: meter.tone === 'limited' || meter.percent >= HIGH_WEEKLY_PERCENT,
  };
}

/** Below this much estimated usage left, an agent's underline reads as nearly spent. */
const LOW_ESTIMATE_PERCENT = 15;

/**
 * An agent's underline: its estimated usage, once it hit a limit lately; an estimate with no
 * limit behind it says nothing worth drawing.
 */
export function estimatedUseOf(view: TeamWorkerView | undefined): WeeklyUse | null {
  const quota = view?.quota;
  if (view?.kind === 'account' || quota?.basis !== 'recent_limits') return null;
  const left = Math.min(100, Math.max(0, Math.round(quota.leftPercent)));
  return { percent: 100 - left, isHigh: left <= LOW_ESTIMATE_PERCENT, isEstimate: true };
}

/** The goals of this team a 監工 member runs the conversation of now. */
export function hostedGoals(
  goals: readonly TeamGoal[] | undefined,
  team: string,
  worker: TeamMemberRef,
): TeamGoal[] {
  const key = workerKey(worker);
  return (goals ?? []).filter(
    (goal) =>
      goal.team === team &&
      !goal.isArchived &&
      goal.lead !== undefined &&
      workerKey(goal.lead.worker) === key &&
      (goal.state === 'running' || goal.state === 'starting'),
  );
}

/** A member's tasks of this role running now, longest first. */
export function runningJobs(
  jobs: readonly TeamJob[] | undefined,
  team: string,
  role: string,
  worker: TeamMemberRef,
): TeamJob[] {
  const key = workerKey(worker);
  return (jobs ?? [])
    .filter(
      (job) =>
        job.place?.team === team &&
        job.place.role === role &&
        isRunning(job.state) &&
        jobWorkerKey(job) === key,
    )
    .sort((first, second) => startOf(first) - startOf(second));
}

const startOf = (job: TeamJob) => Date.parse(job.runStartedAt ?? job.createdAt);

/** The worker's tasks under way in this team, in any role, the earliest first. */
export function teamJobsOf(
  jobs: readonly TeamJob[] | undefined,
  team: string,
  worker: TeamMemberRef,
): TeamJob[] {
  const key = workerKey(worker);
  return (jobs ?? [])
    .filter((job) => job.place?.team === team && isRunning(job.state) && jobWorkerKey(job) === key)
    .sort((first, second) => startOf(first) - startOf(second));
}

export type NowTone = 'run' | 'rest' | 'idle' | 'ok';

export interface NowItem {
  id: string;
  title: string;
  tone: NowTone;
  /** Minutes it has run, for one under way. */
  minutes: number | null;
  /** Why it waits, when it is not plainly queued. */
  note: 'asking' | 'changes' | 'paused' | 'review' | 'quota' | null;
}

export interface LaneNow {
  running: number;
  queued: number;
  review: number;
  items: NowItem[];
  /** Tasks not listed. */
  more: number;
}

const NOW_ORDER: Readonly<Partial<Record<TeamJobState, number>>> = {
  starting: 0,
  working: 0,
  pausing: 0,
  waiting_answer: 1,
  changes_requested: 2,
  paused: 3,
  queued: 4,
  review: 5,
};

function itemOf(job: TeamJob, now: number): NowItem {
  const base = { id: job.id, title: job.title, minutes: null, note: null };
  if (isRunning(job.state)) {
    return {
      ...base,
      tone: 'run',
      minutes: Math.max(0, Math.floor((now - startOf(job)) / 60_000)),
    };
  }
  switch (job.state) {
    case 'waiting_answer':
      return { ...base, tone: 'rest', note: 'asking' };
    case 'changes_requested':
      return { ...base, tone: 'idle', note: 'changes' };
    case 'paused':
      return { ...base, tone: 'idle', note: 'paused' };
    case 'review':
      return { ...base, tone: 'ok', note: 'review' };
    default:
      return isQuotaWait(job)
        ? { ...base, tone: 'rest', note: 'quota' }
        : { ...base, tone: 'idle' };
  }
}

/** What a role is doing: its tasks under way first, then those waiting, then those in review. */
export function laneNow(
  team: string,
  role: string,
  jobs: readonly TeamJob[] | undefined,
  now: number,
  most = 3,
): LaneNow {
  const mine = (jobs ?? []).filter(
    (job) =>
      job.place?.team === team &&
      job.place.role === role &&
      !isLegacy(job) &&
      !isEnded(job.state) &&
      NOW_ORDER[job.state] !== undefined,
  );
  mine.sort((first, second) => {
    const byState = (NOW_ORDER[first.state] ?? 9) - (NOW_ORDER[second.state] ?? 9);
    if (byState !== 0) return byState;
    return isRunning(first.state) ? startOf(first) - startOf(second) : first.rank - second.rank;
  });
  return {
    running: mine.filter((job) => isRunning(job.state)).length,
    queued: mine.filter((job) => job.state === 'queued').length,
    review: mine.filter((job) => job.state === 'review').length,
    items: mine.slice(0, most).map((job) => itemOf(job, now)),
    more: Math.max(0, mine.length - most),
  };
}

export interface GoalItem {
  id: string;
  title: string;
  tone: NowTone;
}

/** 監工's lane: the team's goals it hosts now first, then the quiet ones. */
export function leadNow(
  goals: readonly TeamGoal[] | undefined,
  team: string,
  most = 3,
): { hosting: number; items: GoalItem[]; more: number } {
  const open = (goals ?? []).filter((goal) => goal.team === team && !goal.isArchived);
  const rank = (goal: TeamGoal) =>
    goal.state === 'running' || goal.state === 'starting'
      ? 0
      : goal.state === 'waiting_lead'
        ? 1
        : 2;
  const sorted = [...open].sort(
    (first, second) =>
      rank(first) - rank(second) || second.updatedAt.localeCompare(first.updatedAt),
  );
  return {
    hosting: open.filter((goal) => rank(goal) === 0).length,
    items: sorted.slice(0, most).map((goal) => ({
      id: goal.id,
      title: goal.title,
      tone: rank(goal) === 0 ? 'run' : rank(goal) === 1 ? 'rest' : 'idle',
    })),
    more: Math.max(0, sorted.length - most),
  };
}

export interface Handover {
  seq: number;
  from: string;
  to: string;
  cause: TeamHandoverCause | null;
}

/** Hand-overs in a role this recent show in its 現在 column. */
const HANDOVER_SHOWN_MS = 3 * 60 * 60_000;

/** The role's latest hand-overs, newest first. */
export function recentHandovers(
  entries: readonly TeamActivity[] | undefined,
  role: string,
  now: number,
  most = 2,
): Handover[] {
  const found: Handover[] = [];
  for (let index = (entries ?? []).length - 1; index >= 0 && found.length < most; index -= 1) {
    const entry = entries?.[index];
    if (!entry || entry.role !== role || entry.what.kind !== 'handedOver') continue;
    if (now - Date.parse(entry.at) > HANDOVER_SHOWN_MS) break;
    found.push({
      seq: entry.seq,
      from: entry.what.from.name,
      to: entry.worker?.name ?? '',
      cause: entry.what.cause ?? null,
    });
  }
  return found;
}

export interface Candidate {
  worker: TeamMemberRef;
  name: string;
}

/** Who may still join a role: every account, and for any role but 監工 every agent here. */
export function candidatesFor(
  role: { id: string; members: readonly Pick<TeamMember, 'worker'>[] },
  instances: readonly InstanceView[] | undefined,
  agents: readonly HostAgent[] | undefined,
): { accounts: Candidate[]; agents: Candidate[] } {
  const taken = new Set(role.members.map((member) => workerKey(member.worker)));
  const accounts = (instances ?? [])
    .map((view) => ({ worker: { account: view.instance.id }, name: view.instance.name }))
    .filter((one) => !taken.has(workerKey(one.worker)));
  const here =
    role.id === LEAD_ROLE
      ? []
      : (agents ?? [])
          .map((agent) => ({ worker: { agent: agent.id }, name: agent.name }))
          .filter((one) => !taken.has(workerKey(one.worker)));
  return { accounts, agents: here };
}

export type JoinVerdict = 'ok' | 'already' | 'leadTakesAccounts';

/** Whether `worker` may be dropped on a role. */
export function joinVerdict(
  role: { id: string; members: readonly Pick<TeamMember, 'worker'>[] },
  worker: TeamMemberRef,
): JoinVerdict {
  const key = workerKey(worker);
  if (role.members.some((member) => workerKey(member.worker) === key)) return 'already';
  if (role.id === LEAD_ROLE && 'agent' in worker) return 'leadTakesAccounts';
  return 'ok';
}

/** A member as it joins a role: its kind's first concurrency, no settings of its own. */
export function newMember(candidate: Candidate): TeamMember {
  return {
    worker: candidate.worker,
    name: candidate.name,
    concurrency: FIRST_CONCURRENCY['account' in candidate.worker ? 'account' : 'agent'],
    running: 0,
  };
}

/** The roles of this team a worker sits in, in the roles' order. */
export function rolesOf(team: Team, worker: TeamMemberRef): TeamRole[] {
  const key = workerKey(worker);
  return team.roles.filter((role) =>
    role.members.some((member) => workerKey(member.worker) === key),
  );
}

export interface Share {
  /** Another role of this team, or another team, and how many it may run there. */
  team: string;
  role: string;
  concurrency: number;
}

/** A worker's other assignments, everywhere but this role of this team. */
export function otherShares(view: TeamWorkerView | undefined, team: string, role: string): Share[] {
  return (view?.assignments ?? [])
    .filter((one) => !(one.team === team && one.role === role))
    .map((one) => ({ team: one.team, role: one.role, concurrency: one.concurrency }));
}
