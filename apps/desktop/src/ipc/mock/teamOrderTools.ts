// The work-order tools as the mock's scripted leader calls them: each answers in the shape the
// daemon writes for the main account's Claude (`cm-daemon/src/team/tools_view.rs`), so the
// chat's cards and steps read the same text they will read for real.
import type { Methods } from '../methods';
import type { InstanceId, TeamJob, TeamNewTask, TeamPriority, TeamSettings } from '../types';

type OrderMethod =
  | 'team.create'
  | 'team.update'
  | 'team.move'
  | 'team.accept'
  | 'team.sendBack'
  | 'team.history'
  | 'team.cancel';

export interface OrderToolHost {
  leader: InstanceId;
  folder: string;
  call<M extends OrderMethod>(method: M, params: Methods[M]['params']): Methods[M]['result'];
  jobs(): TeamJob[];
  settings(): TeamSettings;
}

export interface ToolAnswer {
  isError: boolean;
  text: string;
}

const WAIT_REASONS: Record<string, string> = {
  dependencies: 'waits for its dependencies to be accepted',
  factory_paused: 'the factory is paused',
  workers_busy: 'every eligible helper is busy',
  no_eligible_worker: 'no helper this account lists fits its eligibility',
  worker_unavailable: 'its helper cannot take it now (reassign moves it to another)',
  rate_limited: 'too many tasks started this minute',
  open_files_limit:
    'this Mac is close to its limit of open files, so agents on it start nothing new; it starts by itself once fewer than 80% are in use',
};

const GROUPS: Record<string, number> = {
  review: 0,
  failed: 1,
  paused: 2,
  starting: 3,
  working: 3,
  pausing: 3,
  queued: 4,
  changes_requested: 4,
  done: 5,
  cancelled: 5,
};
const PRIORITY_ORDER: readonly TeamPriority[] = ['urgent', 'high', 'normal', 'low'];

const shownId = (job: TeamJob) =>
  job.number > 0 ? `T-${String(job.number).padStart(4, '0')}` : job.id;

function row(job: TeamJob): Record<string, unknown> {
  return {
    id: shownId(job),
    title: job.title,
    state: job.state,
    priority: job.priority,
    ...(job.helperName ? { helper: job.helperName } : {}),
    ...(job.round ? { round: job.round } : {}),
    ...(job.waiting ? { waiting: WAIT_REASONS[job.waiting.reason] ?? job.waiting.reason } : {}),
  };
}

function snapshot(job: TeamJob): Record<string, unknown> {
  return {
    id: shownId(job),
    job: job.id,
    title: job.title,
    state: job.state,
    priority: job.priority,
    ...(job.helperName ? { helper: job.helperName, type: job.agent ? 'agent' : 'account' } : {}),
    ...(job.branch ? { branch: job.branch } : {}),
    ...(job.round ? { round: job.round } : {}),
    ...(job.waiting ? { waiting: WAIT_REASONS[job.waiting.reason] ?? job.waiting.reason } : {}),
    ...(job.note ? { note: job.note } : {}),
  };
}

function sorted(jobs: TeamJob[]): TeamJob[] {
  return [...jobs].sort(
    (a, b) =>
      (GROUPS[a.state] ?? 9) - (GROUPS[b.state] ?? 9) ||
      PRIORITY_ORDER.indexOf(a.priority) - PRIORITY_ORDER.indexOf(b.priority) ||
      a.rank - b.rank ||
      a.number - b.number,
  );
}

const field = (input: Record<string, unknown>, key: string) =>
  typeof input[key] === 'string' ? (input[key] as string) : undefined;

/** Answers one `mcp__team__<tool>` call of the scripted leader. */
export function orderTool(
  host: OrderToolHost,
  tool: string,
  input: Record<string, unknown>,
): ToolAnswer {
  const mine = () => host.jobs().filter((job) => job.leader === host.leader);
  const find = (name: string | undefined): TeamJob => {
    const number = Number((name ?? '').replace(/^[Tt]-/, ''));
    const found = mine().find((job) => job.id === name || (number > 0 && job.number === number));
    if (!found) throw new Error(`there is no task ${name ?? ''} for this account`);
    return found;
  };
  const answer = (value: unknown): ToolAnswer => ({ isError: false, text: JSON.stringify(value) });
  try {
    switch (tool) {
      case 'create_tasks': {
        const created = host.call('team.create', {
          instance: host.leader,
          folder: host.folder,
          tasks: input.tasks as TeamNewTask[],
        });
        return answer({
          jobs: created.map((job) => ({
            job: job.id,
            id: shownId(job),
            title: job.title,
            priority: job.priority,
            state: job.state,
            ...(job.waiting ? { waiting: WAIT_REASONS[job.waiting.reason] } : {}),
          })),
          ...(host.settings().factoryRunning
            ? {}
            : {
                note: 'The factory is paused: these tasks start once the user switches it on in Claude Manager.',
              }),
        });
      }
      case 'list_tasks': {
        const jobs = sorted(mine());
        const limit = typeof input.limit === 'number' ? input.limit : 50;
        return answer({
          tasks: jobs.slice(0, limit).map(row),
          ...(jobs.length > limit ? { more: jobs.length - limit } : {}),
        });
      }
      case 'get_task':
        return answer(snapshot(find(field(input, 'job'))));
      case 'move_task': {
        const job = find(field(input, 'job'));
        const before = field(input, 'before');
        const moved = host.call('team.move', {
          job: job.id,
          ...(input.priority ? { priority: input.priority as TeamPriority } : {}),
          ...(before ? { before: find(before).id } : {}),
        });
        return answer(snapshot(moved));
      }
      case 'update_task': {
        const job = find(field(input, 'job'));
        const changed = host.call('team.update', {
          job: job.id,
          ...(field(input, 'title') ? { title: field(input, 'title') } : {}),
          ...(input.priority ? { priority: input.priority as TeamPriority } : {}),
        });
        return answer(snapshot(changed));
      }
      case 'accept': {
        const job = find(field(input, 'job'));
        const accepted = host.call('team.accept', { job: job.id, note: field(input, 'note') });
        const unblocked = mine()
          .filter(
            (other) =>
              other.state === 'queued' &&
              (other.dependsOn ?? []).includes(job.id) &&
              (other.dependsOn ?? []).every(
                (id) => host.jobs().find((candidate) => candidate.id === id)?.state === 'done',
              ),
          )
          .map(shownId);
        return answer({ ...snapshot(accepted), ...(unblocked.length ? { unblocked } : {}) });
      }
      case 'send_back': {
        const job = find(field(input, 'job'));
        const sent = host.call('team.sendBack', {
          job: job.id,
          feedback: field(input, 'feedback') ?? '',
        });
        return answer({
          ...snapshot(sent),
          next: `It goes back to ${sent.helperName} in the same conversation and branch, ahead of new tasks of its priority, and returns to review when done.`,
        });
      }
      case 'cancel':
        return answer(snapshot(host.call('team.cancel', { job: find(field(input, 'job')).id })));
      case 'factory': {
        const jobs = sorted(mine());
        const counts: Record<string, number> = {};
        for (const job of jobs) counts[job.state] = (counts[job.state] ?? 0) + 1;
        const review = jobs.filter((job) => job.state === 'review').map(shownId);
        const next = jobs
          .filter((job) => job.state === 'queued' || job.state === 'changes_requested')
          .slice(0, 5)
          .map(row);
        return answer({
          factory: host.settings().factoryRunning ? 'running' : 'paused',
          counts,
          ...(review.length ? { review } : {}),
          ...(next.length ? { next } : {}),
        });
      }
      case 'wait': {
        const names = Array.isArray(input.jobs) ? (input.jobs as string[]) : [];
        return answer({ jobs: names.map((name) => snapshot(find(name))) });
      }
      case 'history': {
        const job = find(field(input, 'job'));
        const history = host.call('team.history', { job: job.id });
        return answer({
          id: shownId(job),
          task: history.task,
          entries: history.entries.map((entry) => {
            switch (entry.kind) {
              case 'created':
                return { kind: 'created', by: 'main_account', at: entry.at };
              case 'attempt':
                return {
                  kind: 'run',
                  helper: entry.worker.name,
                  cause: entry.cause,
                  branch: entry.branch,
                  outcome: entry.outcome,
                  workedSeconds: entry.workedSeconds,
                  startedAt: entry.startedAt,
                  endedAt: entry.endedAt,
                  ...(entry.commits?.length ? { commits: entry.commits } : {}),
                };
              case 'review':
                return {
                  kind: 'review',
                  round: entry.round,
                  by: 'main_account',
                  verdict: entry.verdict,
                  text: entry.text,
                  at: entry.at,
                };
              case 'question':
                return { kind: 'question', question: entry.question };
              case 'answer':
                return {
                  kind: 'answer',
                  question: entry.question,
                  by: entry.by,
                  text: entry.text,
                  at: entry.at,
                };
              case 'check':
                return {
                  kind: 'check',
                  command: entry.command,
                  outcome: entry.outcome,
                  streak: entry.streak,
                  action: entry.action,
                  output: entry.output,
                  at: entry.endedAt,
                };
              case 'reassigned':
                return {
                  kind: 'reassigned',
                  from: entry.from.name,
                  contextLost: entry.contextLost,
                  at: entry.at,
                };
              case 'retry':
                return {
                  kind: 'retry',
                  by: entry.by === 'user' ? 'user' : entry.by ? 'main_account' : 'claude_manager',
                  at: entry.at,
                };
              case 'cancelled':
                return {
                  kind: 'cancelled',
                  by: entry.by === 'user' ? 'user' : 'main_account',
                  at: entry.at,
                };
              // Phase 2 (docs/team-dispatch.md): the mock of part C2 shows them whole.
              case 'cross_review':
                return { kind: 'cross_review', round: entry.round, at: entry.at };
              case 'escalated':
                return { kind: 'escalated', level: entry.level, at: entry.at };
              case 'merge':
                return { kind: 'merge', branch: entry.branch, at: entry.at };
              default: {
                const unknown: never = entry;
                return unknown;
              }
            }
          }),
        });
      }
      default:
        return { isError: true, text: JSON.stringify({ error: `there is no tool named ${tool}` }) };
    }
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    return { isError: true, text: JSON.stringify({ error: message }) };
  }
}
