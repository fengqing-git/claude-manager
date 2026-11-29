// The 派工計畫 card: the tasks one `create_tasks` call of 監工 handed out, as stages that follow
// one another by their dependencies, the tasks of one role in a stage drawn as one node.
import { answerOf } from '@/features/claudeChat/team/toolResult';
import type { TaskPlatform, TeamJob, TeamJobState } from '@/ipc/types';

/** What `create_tasks` said of one task (dispatch v4); older answers say nothing. */
export type PlanOutcome = 'placed' | 'borrowed' | 'do_it_yourself' | 'needs_owner';

export interface PlannedTask {
  key: string;
  title: string;
  role: string | null;
  job: TeamJob | null;
  /** Keys of the planned tasks it waits for. */
  after: string[];
  outcome: PlanOutcome | null;
  /** The milestone (里程碑) it belongs to: its task's, else what 監工 wrote. */
  milestone: string | null;
  /** Where its result must work: its task's, else what 監工 wrote; null for anywhere. */
  platform: TaskPlatform | null;
}

export interface PlanNode {
  key: string;
  role: string | null;
  tasks: PlannedTask[];
}

export interface Plan {
  tasks: PlannedTask[];
  stages: PlanNode[][];
  roles: number;
}

const MAX_TASKS = 50;
const LEAD = 'lead';
const MAX_TITLE = 200;
const MAX_MILESTONE = 80;

const record = (value: unknown): Record<string, unknown> | null =>
  typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;

const words = (value: unknown): string =>
  typeof value === 'string' ? value.trim().slice(0, MAX_TITLE) : '';

/** A milestone as one trimmed line of at most 80 characters; null when there is none. */
export function milestoneOf(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  // biome-ignore lint/suspicious/noControlCharactersInRegex: a milestone is one line.
  const line = value.replace(/[\u0000-\u001f\u007f-\u009f\s]+/g, ' ').trim();
  return Array.from(line).slice(0, MAX_MILESTONE).join('').trim() || null;
}

const PLATFORMS: ReadonlySet<string> = new Set(['linux', 'mac', 'windows', 'linux_and_mac']);

/** A platform as the task or 監工's call names it; null for `any` or a word it does not know. */
function platformOf(value: unknown): TaskPlatform | null {
  return typeof value === 'string' && PLATFORMS.has(value) ? (value as TaskPlatform) : null;
}

const OUTCOMES: ReadonlySet<string> = new Set([
  'placed',
  'borrowed',
  'do_it_yourself',
  'needs_owner',
]);

/**
 * The jobs the call's answer names, in the order of its tasks, and what became of each: a task
 * 監工 does itself has no job.
 */
function answeredJobs(output: string): { job: string; outcome: PlanOutcome | null }[] {
  const answer = output ? answerOf(output) : null;
  const jobs = Array.isArray(answer?.jobs) ? answer.jobs : [];
  return jobs.map((entry) => {
    const found = record(entry);
    const outcome = typeof found?.outcome === 'string' ? found.outcome : '';
    return {
      job: words(found?.job),
      outcome: OUTCOMES.has(outcome) ? (outcome as PlanOutcome) : null,
    };
  });
}

/**
 * What a task's `depends_on` names, as keys of the plan: `"#2"` is the batch's second task (as
 * 監工's tool writes it), a number the same, a title or a task's id the task it names. Also says
 * whether something named could not be matched, when the task's own list has the rest.
 */
function dependencyKeys(
  value: unknown,
  titles: readonly string[],
  keys: readonly string[],
): { found: string[]; isPartial: boolean } {
  const list = Array.isArray(value) ? value : value === undefined ? [] : [value];
  const found: string[] = [];
  let isPartial = false;
  const byPlace = (place: number) => {
    // Places count from 1 as people write them; 0 can only mean the first.
    const key = keys[place >= 1 ? place - 1 : place];
    if (key === undefined) isPartial = true;
    else found.push(key);
  };
  for (const one of list) {
    if (typeof one === 'number' && Number.isInteger(one)) {
      byPlace(one);
      continue;
    }
    if (typeof one !== 'string') continue;
    const named = one.trim();
    const place = /^#(\d{1,3})$/.exec(named)?.[1];
    if (place !== undefined) {
      byPlace(Number(place));
      continue;
    }
    const at = titles.indexOf(named);
    if (at >= 0) found.push(keys[at] as string);
    else if (keys.includes(named)) found.push(named);
    else isPartial = true;
  }
  return { found, isPartial };
}

export function planOf(
  input: unknown,
  output: string,
  jobs: readonly TeamJob[] | undefined,
): Plan | null {
  const tasks = record(input)?.tasks;
  if (!Array.isArray(tasks) || tasks.length === 0) return null;
  const given = tasks.slice(0, MAX_TASKS).map((task) => record(task) ?? {});
  const answered = answeredJobs(output);
  const byId = new Map((jobs ?? []).map((job) => [job.id, job]));
  const titles = given.map((task) => words(task.title));
  const keys = given.map((_, index) => answered[index]?.job || `planned-${index}`);
  const planned: PlannedTask[] = given.map((task, index) => {
    const key = keys[index] as string;
    const job = byId.get(key) ?? null;
    const outcome = answered[index]?.outcome ?? null;
    const named = words(task.role);
    // The plan as 監工 drew it; a task's own list loses what was accepted since.
    const drawn = dependencyKeys(task.depends_on ?? task.dependsOn, titles, keys);
    // What could not be matched (a task from before this call) the task's own list knows.
    const after = drawn.isPartial
      ? [...new Set([...drawn.found, ...(job?.dependsOn ?? [])])]
      : drawn.found;
    return {
      key,
      title: job?.title ?? (titles[index] || ''),
      // What 監工 does itself stays with 監工.
      role: outcome === 'do_it_yourself' ? LEAD : (job?.place?.role ?? (named || null)),
      job,
      after: after.length > 0 ? after : (job?.dependsOn ?? []),
      outcome,
      milestone: job ? milestoneOf(job.place?.work?.milestone) : milestoneOf(task.milestone),
      platform: job ? platformOf(job.place?.work?.platform) : platformOf(task.platform),
    };
  });
  return { tasks: planned, stages: stagesOf(planned), roles: countRoles(planned) };
}

function countRoles(tasks: readonly PlannedTask[]): number {
  return new Set(tasks.map((task) => task.role ?? '')).size;
}

/** Each task's stage: one after the latest stage of what it waits for within the plan. */
function stagesOf(tasks: readonly PlannedTask[]): PlanNode[][] {
  const index = new Map(tasks.map((task) => [task.key, task]));
  const depth = new Map<string, number>();
  const visit = (task: PlannedTask, path: Set<string>): number => {
    const known = depth.get(task.key);
    if (known !== undefined) return known;
    if (path.has(task.key)) return 0;
    path.add(task.key);
    let deepest = -1;
    for (const key of task.after) {
      const before = index.get(key);
      if (before) deepest = Math.max(deepest, visit(before, path));
    }
    path.delete(task.key);
    depth.set(task.key, deepest + 1);
    return deepest + 1;
  };
  const stages: PlanNode[][] = [];
  for (const task of tasks) {
    const at = visit(task, new Set());
    const stage = stages[at] ?? [];
    stages[at] = stage;
    const node = stage.find((candidate) => candidate.role === task.role);
    if (node) node.tasks.push(task);
    else stage.push({ key: task.key, role: task.role, tasks: [task] });
  }
  return stages.filter((stage) => stage !== undefined);
}

export type NodeStanding =
  | 'needsYou'
  | 'running'
  | 'review'
  | 'done'
  | 'failed'
  | 'paused'
  | 'queued'
  | 'planned';

const ORDER: readonly NodeStanding[] = [
  'needsYou',
  'running',
  'paused',
  'review',
  'failed',
  'queued',
  'done',
  'planned',
];

function standingOfState(job: TeamJob | null): NodeStanding {
  if (!job) return 'planned';
  const state: TeamJobState = job.state;
  if (state === 'waiting_answer') return job.question?.to === 'owner' ? 'needsYou' : 'running';
  if (state === 'starting' || state === 'working' || state === 'pausing') return 'running';
  if (state === 'review') return 'review';
  if (state === 'done') return 'done';
  if (state === 'failed') return 'failed';
  if (state === 'paused') return 'paused';
  if (state === 'changes_requested') return 'running';
  return 'queued';
}

/** Where a node stands: what of its tasks most needs a look. */
export function nodeStanding(node: PlanNode): NodeStanding {
  const standings = node.tasks.map((task) => standingOfState(task.job));
  for (const standing of ORDER) {
    if (standing === 'done') {
      if (standings.every((one) => one === 'done')) return 'done';
      continue;
    }
    if (standings.includes(standing)) return standing;
  }
  return 'done';
}
