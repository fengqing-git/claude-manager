// What this session has running on the side: subagents, background commands and whatever else the
// CLI reports. Pure functions over the list; `chatModel` calls them as events come in.
import type { ChatItem, ToolChild, ToolItem } from '../chatModel';

const MAX_TASKS = 400;
const MAX_STEPS = 200;
const MAX_RESULT_CHARS = 256 * 1024;

export type TaskKind = 'agent' | 'shell' | 'monitor' | 'workflow' | 'other';
export type TaskState = 'running' | 'done' | 'failed' | 'stopped';

export interface BackgroundTask {
  /** The tool call that started it when there was one, else the CLI's own id for it. */
  id: string;
  kind: TaskKind;
  title: string;
  /** Which agent it runs, or the CLI's word for a kind of task this view has no name for. */
  detail: string;
  command: string;
  state: TaskState;
  /** Outlives the call that started it: the turn may end while it runs. */
  isBackground: boolean;
  /** Null for a task read from a saved session, whose times were not kept. */
  startedAt: number | null;
  endedAt: number | null;
  /** What the CLI calls it: an agent's id, or the id of a background task. */
  cliId: string | null;
  /** What a subagent called, in order. */
  steps: readonly ToolChild[];
  /** The CLI's own line on how it ended. */
  summary: string;
  /** A subagent's answer, or the tail of what a command wrote. */
  result: string;
  /** The subagent handed its report back: anything else that comes as its result only points to it. */
  isHandedBack: boolean;
  isCleared: boolean;
  /** What a subagent's latest request ran on, as the CLI names it; null until it has said. */
  model: string | null;
  effort: string | null;
  /** The branch of the worktree a subagent works in (its folder's name when unknown); null in none. */
  branch: string | null;
  /** The `cliId` of the subagent that started it; absent for one of the main loop. */
  parent?: string;
  /** A stop asked elsewhere waits for the CLI's answer (the daemon's engine says). */
  isStopping?: true;
}

/** A subagent's model and effort, as one of its requests or its saved session gives them. */
export interface AgentRun {
  model: string;
  effort: string | null;
}

/** What one entry of the CLI's in-flight list says. */
export interface InFlightTask {
  id: string;
  type: string;
  description: string;
  command: string;
  detail: string;
}

export interface TaskEnd {
  task: string | null;
  tool: string | null;
  status: string;
  summary: string;
  result: string;
}

export interface LaunchedTask {
  id: string;
  name: string;
}

export function isFinished(task: BackgroundTask): boolean {
  return task.state !== 'running';
}

/** Whether a call starts a task, going by what it asks for. A command can still move there later. */
export function taskKindOf(tool: string, input: unknown): TaskKind | null {
  if (tool === 'Agent' || tool === 'Task') return 'agent';
  if (tool === 'Monitor') return 'monitor';
  if (tool === 'Workflow') return 'workflow';
  if (tool === 'Bash' && field(input, 'run_in_background') === true) return 'shell';
  return null;
}

function field(input: unknown, key: string): unknown {
  return typeof input === 'object' && input !== null
    ? (input as Record<string, unknown>)[key]
    : undefined;
}

function stringField(input: unknown, key: string): string {
  const value = field(input, key);
  return typeof value === 'string' ? value.trim() : '';
}

function firstLine(value: string): string {
  return value.split('\n', 1)[0] ?? '';
}

function titleFrom(input: unknown): string {
  return (
    stringField(input, 'description') ||
    stringField(input, 'name') ||
    firstLine(stringField(input, 'command'))
  );
}

function newTask(id: string, kind: TaskKind, startedAt: number | null): BackgroundTask {
  return {
    id,
    kind,
    title: '',
    detail: '',
    command: '',
    state: 'running',
    isBackground: kind !== 'agent',
    startedAt,
    endedAt: null,
    cliId: null,
    steps: [],
    summary: '',
    result: '',
    isHandedBack: false,
    isCleared: false,
    model: null,
    effort: null,
    branch: null,
  };
}

const HANDBACK_TOOL = 'SubagentHandback';

/** The report a subagent's hand-back call carries, when the call's input came through whole. */
function handedBack(step: ToolChild): string {
  const message = field(step.input, 'message');
  return typeof message === 'string' ? message.slice(0, MAX_RESULT_CHARS) : '';
}

function fromCall(
  id: string,
  kind: TaskKind,
  tool: string,
  input: unknown,
  startedAt: number | null,
): BackgroundTask {
  return {
    ...newTask(id, kind, startedAt),
    title: titleFrom(input),
    detail: stringField(input, 'subagent_type'),
    command: tool === 'Bash' ? stringField(input, 'command') : '',
    isBackground: kind !== 'agent' || field(input, 'run_in_background') === true,
  };
}

/** The oldest finished ones make way; nothing still running is ever dropped. */
function withTask(tasks: readonly BackgroundTask[], task: BackgroundTask): BackgroundTask[] {
  const all = [...tasks, task];
  if (all.length <= MAX_TASKS) return all;
  const oldest = all.findIndex(isFinished);
  return oldest < 0 ? all : all.filter((_, index) => index !== oldest);
}

function update(
  tasks: readonly BackgroundTask[],
  matches: (task: BackgroundTask) => boolean,
  change: (task: BackgroundTask) => BackgroundTask,
): readonly BackgroundTask[] {
  return tasks.map((task) => (matches(task) ? change(task) : task));
}

function settled(task: BackgroundTask, state: TaskState, now: number): BackgroundTask {
  return { ...task, state, endedAt: task.endedAt ?? now };
}

/** `parent`: the subagent whose call it is. */
export function startCall(
  tasks: readonly BackgroundTask[],
  id: string,
  kind: TaskKind,
  tool: string,
  input: unknown,
  now: number,
  parent: string | null = null,
): readonly BackgroundTask[] {
  if (tasks.some((task) => task.id === id)) return tasks;
  const task = fromCall(id, kind, tool, input, now);
  return withTask(tasks, parent ? { ...task, parent } : task);
}

/** A call came back. A launch only says the task is on its way; anything else is how it ended. */
export function endCall(
  tasks: readonly BackgroundTask[],
  id: string,
  call: ToolChild | null,
  end: { isError: boolean; text: string; launched: LaunchedTask | null },
  now: number,
): readonly BackgroundTask[] {
  const known = tasks.find((task) => task.id === id);
  if (end.launched) {
    const { id: cliId, name } = end.launched;
    const launch = (task: BackgroundTask): BackgroundTask => ({
      ...task,
      cliId,
      isBackground: true,
      title: task.title || name,
    });
    if (known) return update(tasks, (task) => task === known, launch);
    // A command that went on too long, or that the person moved there: it began as any other call.
    return call
      ? withTask(
          tasks,
          launch(
            fromCall(id, kindOfLaunch(call.tool), call.tool, call.input, call.startedAt ?? now),
          ),
        )
      : tasks;
  }
  if (!known || isFinished(known)) return tasks;
  const isStillGoing = known.kind === 'agent' && known.isBackground && known.cliId && !end.isError;
  if (isStillGoing) return tasks;
  return update(
    tasks,
    (task) => task === known,
    (task) => ({
      ...settled(task, end.isError ? 'failed' : 'done', now),
      result: task.result || (task.isHandedBack ? '' : end.text),
    }),
  );
}

function kindOfLaunch(tool: string): TaskKind {
  return taskKindOf(tool, { run_in_background: true }) ?? 'other';
}

/** A subagent started. A workflow's agents all name the workflow's call: each is a task of its own. */
export function startAgent(
  tasks: readonly BackgroundTask[],
  event: {
    tool: string | null;
    agent: string;
    description: string;
    type: string;
    isBackground: boolean;
    parent?: string | null;
  },
  now: number,
): readonly BackgroundTask[] {
  const parent = event.parent && event.parent !== event.agent ? event.parent : null;
  const running = (task: BackgroundTask): BackgroundTask => ({
    ...task,
    ...(parent ? { parent } : {}),
    cliId: event.agent,
    title: event.description || task.title,
    detail: event.type || task.detail,
    isBackground: task.isBackground || event.isBackground,
    state: 'running',
    endedAt: null,
    isCleared: false,
  });
  const owner = tasks.find(
    (task) =>
      task.cliId === event.agent ||
      (task.id === event.tool && task.kind === 'agent' && task.cliId === null),
  );
  if (owner) return update(tasks, (task) => task === owner, running);
  return withTask(tasks, running(newTask(`agent-${event.agent}`, 'agent', now)));
}

export function endAgent(
  tasks: readonly BackgroundTask[],
  event: { agent: string; reason: string; answer: string },
  now: number,
): readonly BackgroundTask[] {
  const state: TaskState =
    event.reason === 'answer' ? 'done' : event.reason === 'aborted' ? 'stopped' : 'failed';
  return update(
    tasks,
    (task) => task.cliId === event.agent,
    (task) => {
      const answer = event.answer.slice(0, MAX_RESULT_CHARS);
      return {
        ...settled(task, state, now),
        result: task.isHandedBack ? task.result || answer : answer || task.result,
      };
    },
  );
}

/** A subagent's request went out: the latest one says what it runs on. */
export function setAgentRun(
  tasks: readonly BackgroundTask[],
  agent: string,
  run: AgentRun,
): readonly BackgroundTask[] {
  const isNews = (task: BackgroundTask) =>
    task.cliId === agent && (task.model !== run.model || task.effort !== run.effort);
  if (!tasks.some(isNews)) return tasks;
  return update(tasks, isNews, (task) => ({ ...task, model: run.model, effort: run.effort }));
}

/** The worktree a subagent works in, told by the agent's id or by the call that started it. */
export function setBranch(
  tasks: readonly BackgroundTask[],
  of: { agent: string } | { call: string },
  branch: string,
): readonly BackgroundTask[] {
  const isNews = (task: BackgroundTask) =>
    task.kind === 'agent' &&
    task.branch !== branch &&
    ('agent' in of ? task.cliId === of.agent : task.id === of.call);
  return tasks.some(isNews) ? update(tasks, isNews, (task) => ({ ...task, branch })) : tasks;
}

export function addStep(
  tasks: readonly BackgroundTask[],
  agent: string,
  step: ToolChild,
): readonly BackgroundTask[] {
  return update(
    tasks,
    (task) => task.cliId === agent,
    (task) =>
      step.tool === HANDBACK_TOOL
        ? {
            ...task,
            steps: [...task.steps, step].slice(-MAX_STEPS),
            isHandedBack: true,
            result: handedBack(step) || task.result,
          }
        : { ...task, steps: [...task.steps, step].slice(-MAX_STEPS) },
  );
}

export function endStep(
  tasks: readonly BackgroundTask[],
  agent: string,
  id: string,
  change: Pick<ToolChild, 'state' | 'output' | 'blocked'>,
): readonly BackgroundTask[] {
  return update(
    tasks,
    (task) => task.cliId === agent,
    (task) => ({
      ...task,
      steps: task.steps.map((step) => (step.id === id ? { ...step, ...change } : step)),
    }),
  );
}

function stateOfStatus(status: string): TaskState {
  if (status === 'failed') return 'failed';
  if (status === 'killed' || status === 'stopped') return 'stopped';
  return 'done';
}

/** The CLI's word that a task ended. It has the last say, even over a guess made before it came. */
export function endTask(
  tasks: readonly BackgroundTask[],
  end: TaskEnd,
  now: number,
): readonly BackgroundTask[] {
  const known = tasks.find(
    (task) =>
      (end.task !== null && task.cliId === end.task) || (end.tool !== null && task.id === end.tool),
  );
  const state = stateOfStatus(end.status);
  // A subagent's own word outranks the notification's copy, which after a hand-back only points to it.
  const keepsItsOwn = (task: BackgroundTask) =>
    task.kind === 'agent' && (task.isHandedBack || task.result !== '');
  const ended = (task: BackgroundTask): BackgroundTask => ({
    ...task,
    state,
    endedAt: task.endedAt ?? now,
    summary: end.summary,
    result: keepsItsOwn(task) ? task.result : end.result.slice(0, MAX_RESULT_CHARS) || task.result,
  });
  if (known) return update(tasks, (task) => task === known, ended);
  const id = end.task ?? end.tool;
  if (id === null) return tasks;
  // Started before this view was listening: all there is to go on is how it ended.
  return withTask(tasks, ended({ ...newTask(id, 'other', null), title: end.summary }));
}

function kindOfType(type: string): TaskKind {
  if (type === 'subagent') return 'agent';
  if (type === 'shell') return 'shell';
  if (type === 'monitor') return 'monitor';
  if (type === 'workflow') return 'workflow';
  return 'other';
}

/**
 * The CLI's list of what is in flight, as a turn ends. It brings in what no call announced, and a
 * background task missing from it is over even if its word never comes (a subagent's command ends
 * with the subagent, and no notification follows).
 */
export function matchInFlight(
  tasks: readonly BackgroundTask[],
  list: readonly InFlightTask[],
  now: number,
): readonly BackgroundTask[] {
  const listed = new Set(list.map((item) => item.id));
  const known = new Set(tasks.flatMap((task) => (task.cliId ? [task.cliId] : [])));
  const kept = update(
    tasks,
    (task) => task.state === 'running' && task.isBackground && task.cliId !== null,
    (task) => (task.cliId && listed.has(task.cliId) ? task : settled(task, 'done', now)),
  );
  return list
    .filter((item) => !known.has(item.id))
    .reduce<readonly BackgroundTask[]>((all, item) => {
      const kind = kindOfType(item.type);
      return withTask(all, {
        ...newTask(item.id, kind, now),
        cliId: item.id,
        title: item.description || firstLine(item.command),
        detail: item.detail || (kind === 'other' ? item.type : ''),
        command: item.command,
        isBackground: true,
      });
    }, kept);
}

/** A turn ended: nothing that was waited for can go on. Background tasks are not waited for. */
export function settleForeground(
  tasks: readonly BackgroundTask[],
  state: TaskState,
  now: number,
): readonly BackgroundTask[] {
  return update(
    tasks,
    (task) => task.state === 'running' && !task.isBackground,
    (task) => settled(task, state, now),
  );
}

/** The CLI stopped the task it knows as `cliId` at the view's request: it is stopped now. */
export function markStopped(
  tasks: readonly BackgroundTask[],
  cliId: string,
  now: number,
): readonly BackgroundTask[] {
  const isRunning = (task: BackgroundTask) => task.cliId === cliId && task.state === 'running';
  return tasks.some(isRunning)
    ? update(tasks, isRunning, (task) => settled(task, 'stopped', now))
    : tasks;
}

export type TaskResultItem = Extract<ChatItem, { kind: 'task_result' }>;

/**
 * The conversation's row for a background task that ended, in the CLI's word or by a stop that
 * worked; null for one still running and for a call the turn waited for.
 */
export function taskResultOf(task: BackgroundTask, now: number): TaskResultItem | null {
  if (!task.isBackground || task.state === 'running') return null;
  return {
    kind: 'task_result',
    id: `task-result-${task.id}`,
    taskId: task.id,
    taskKind: task.kind,
    title: task.title,
    state: task.state,
    summary: task.summary,
    durationMs: taskDuration(task, now),
  };
}

/** The session is gone, and all it was running with it. */
export function settleAll(
  tasks: readonly BackgroundTask[],
  now: number,
): readonly BackgroundTask[] {
  return update(
    tasks,
    (task) => task.state === 'running',
    (task) => settled(task, 'stopped', now),
  );
}

export function clearFinished(tasks: readonly BackgroundTask[]): readonly BackgroundTask[] {
  return update(tasks, isFinished, (task) => ({ ...task, isCleared: true }));
}

/** The conversation starts over: what is still running is still running. */
export function keepRunning(tasks: readonly BackgroundTask[]): readonly BackgroundTask[] {
  return tasks.filter((task) => !isFinished(task));
}

export function revealTasks(
  tasks: readonly BackgroundTask[],
  ids: readonly string[],
): readonly BackgroundTask[] {
  return update(
    tasks,
    (task) => task.isCleared && ids.includes(task.id),
    (task) => ({ ...task, isCleared: false }),
  );
}

/** Replaces what a running command has written so far. */
export function setOutput(
  tasks: readonly BackgroundTask[],
  cliId: string,
  output: string,
): readonly BackgroundTask[] {
  return update(
    tasks,
    (task) => task.cliId === cliId && task.result !== output,
    (task) => ({ ...task, result: output.slice(0, MAX_RESULT_CHARS) }),
  );
}

/** A saved session's tasks. How long each took was not kept, so no time is shown for them. */
export function tasksFromSaved(tools: readonly ToolItem[]): readonly BackgroundTask[] {
  return tools.flatMap((tool) => {
    const kind = taskKindOf(tool.tool, tool.input);
    if (!kind) return [];
    const task = fromCall(tool.id, kind, tool.tool, tool.input, null);
    // A word that never came means nobody knows how it ended; its process is gone by now.
    const isLost = task.isBackground && !tool.ended;
    return [
      {
        ...task,
        state: stateOfSaved(tool, isLost),
        summary: tool.ended?.summary ?? '',
        result: isLost ? '' : tool.output,
        model: tool.agentRun?.model ?? null,
        effort: tool.agentRun?.effort ?? null,
      },
    ];
  });
}

function stateOfSaved(tool: ToolItem, isLost: boolean): TaskState {
  if (tool.ended) return stateOfStatus(tool.ended.status);
  if (tool.state === 'error') return 'failed';
  return isLost || tool.state === 'stopped' ? 'stopped' : 'done';
}

/** How long it has run or ran; null when that isn't known. */
export function taskDuration(task: BackgroundTask, now: number): number | null {
  if (task.startedAt === null) return null;
  return (task.endedAt ?? now) - task.startedAt;
}

// biome-ignore lint/suspicious/noControlCharactersInRegex: control characters are the target.
const TERMINAL_CODES = /\u001b(?:\[[0-9;?]*[ -/]*[@-~]|\][^\u0007]*\u0007|[@-Z\\^_])/g;

/** What a command wrote, as it would read: no color codes, and a redrawn line at its last state. */
export function plainOutput(text: string): string {
  return text
    .replace(TERMINAL_CODES, '')
    .split('\n')
    .map((line) => line.replace(/\r+$/, '').split('\r').pop() ?? '')
    .join('\n');
}

/** `exit code 1: No matches found` out of the CLI's line about a finished command. */
export function exitOf(summary: string): { code: number; note: string } | null {
  const match = /\(exit code (\d+)(?::\s*([^)]*))?\)\s*$/.exec(summary);
  return match ? { code: Number(match[1]), note: match[2] ?? '' } : null;
}
