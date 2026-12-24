// A command the CLI moved to the background answers at once; what came of it is told later, as a task
// that ended. Here the two are put together: the command's own line says how it ended, and the row
// that tells of the end says which command that was.
import type { ChatItem, ToolItem } from '../chatModel';
import { commandName, shellOf } from '../runs/commandWords';
import { type TaskResultItem, taskKindOf } from '../tasks/taskModel';
import { isFailed, isStopped } from '../toolActivity';
import { toolLabel } from '../toolSummary';
import {
  exitCodeOnHost,
  isCommand,
  isEndUntold,
  isOnHost,
  movedTo,
  saysHowItLeft,
} from '../tools/hostCommand';

/** All the CLI says of what ended, when that is a call to a server that it moved. */
const SERVER_TASK = /^MCP task \S+ \(([^/()]+)\/([^()]+)\)/;

type End = Pick<ToolItem, 'state' | 'output' | 'endedAt'>;
type Word = Pick<TaskResultItem, 'state' | 'summary' | 'output' | 'endedAt'>;

/** A call by the CLI's id for it, which an item read from the record has behind a letter. */
const callId = ({ id }: ToolItem) => id.replace(/^c-/, '');

/** What a command in the account's own Linux had written when it was moved: all but the last line. */
function writtenBefore({ tool, output }: ToolItem): string {
  return tool === 'Bash' ? output.trimEnd().replace(/(?:^|\n)[^\n]*$/, '') : '';
}

/** What a call gave back; the record has line breaks around what a server answered. */
const givenBack = (call: ToolItem) => (isOnHost(call) ? call.output.trim() : call.output);

/** A past session's word on the task a call started: it comes with the call, not in a row. */
function savedWord({ ended }: ToolItem): Word | null {
  if (!ended) return null;
  const { status, summary } = ended;
  if (status === 'failed') return { state: 'failed', summary };
  return { state: status === 'killed' || status === 'stopped' ? 'stopped' : 'done', summary };
}

/** What came of a moved command; null where nobody says. */
function endOf(call: ToolItem, result: Word): End | null {
  const { state, summary, endedAt } = result;
  // Read from the record, a call has what it gave back in the end in place of the CLI's word.
  const output = result.output || (movedTo(call) === null ? givenBack(call) : '');
  if (state === 'stopped') return { state, output: output || writtenBefore(call), endedAt };
  // One on the computer says itself how it left, whatever the CLI or the record makes of that. To
  // the CLI it is completed as well where nothing says so: over, and no more than that.
  if (call.tool === 'mcp__host__run' && (state === 'done' || saysHowItLeft(output))) {
    return { state: 'done', output: output || call.output, endedAt };
  }
  if (state === 'failed') {
    // Nothing more it wrote is kept: the CLI's own line on its end closes what there is.
    const said = output || [writtenBefore(call), summary].filter(Boolean).join('\n');
    return { state: 'error', output: said, endedAt };
  }
  // Completed, the CLI calls a job as well that only began: it says so itself, or nobody does.
  if (isOnHost(call) && !output) return null;
  return { state, output: output || writtenBefore(call), endedAt };
}

const settledCalls = new WeakMap<ToolItem, { end: End; shown: ToolItem }>();

/** `call` with its end: the same object while that is the same, so its line is not drawn again. */
function settledAs(call: ToolItem, end: End): ToolItem {
  const was = settledCalls.get(call);
  if (
    was?.end.state === end.state &&
    was.end.output === end.output &&
    was.end.endedAt === end.endedAt
  ) {
    return was.shown;
  }
  const { detail: _said, endedAt: _moved, ...rest } = call;
  const shown: ToolItem = { ...rest, ...end, isBack: true };
  settledCalls.set(call, { end, shown });
  return shown;
}

/** The end of a command on the computer in its own words: its name, how it left, how long it took. */
function toldAs(result: TaskResultItem, call: ToolItem): TaskResultItem | null {
  // Its own words are not here: completed, as the CLI calls it, is no word on how it left.
  if (!call.isBack || isEndUntold(call)) return null;
  const { startedAt, endedAt } = call;
  const isTimed = startedAt !== undefined && endedAt !== undefined;
  const code = exitCodeOnHost(call.output);
  return {
    ...result,
    taskKind: 'shell',
    title: shellOf(call).name || result.title,
    state: isFailed(call) ? 'failed' : isStopped(call) ? 'stopped' : 'done',
    durationMs: isTimed ? Math.max(0, endedAt - startedAt) : null,
    ...(code === undefined ? {} : { exitCode: code }),
  };
}

/** The end of a command on the computer whose call nobody has here, by the words that are. */
function toldRun(result: TaskResultItem, isNamed: boolean): TaskResultItem | null {
  const output = result.output ?? '';
  const code = exitCodeOnHost(output);
  const isDone = result.state === 'done';
  // Completed, the CLI calls it however it left: its own words tell, or who knows what it ran.
  if (isDone && !isNamed && !saysHowItLeft(output)) return null;
  const hasFailed = isDone && saysHowItLeft(output) && code !== 0 && !(isNamed && code === 1);
  return {
    ...result,
    taskKind: 'shell',
    title: isNamed ? commandName(result.title) : result.title,
    state: hasFailed ? 'failed' : result.state,
    ...(code === undefined ? {} : { exitCode: code }),
  };
}

/** The end of a call nobody has here: by the tool, not by the CLI's sentence with an id in it. */
function toldAlone(result: TaskResultItem): TaskResultItem | null {
  if (result.isUntold) return null;
  const unnamed = SERVER_TASK.exec(result.title);
  const [, server, tool] = unnamed ?? SERVER_TASK.exec(result.summary) ?? [];
  if (!server || !tool) return result;
  const name = `mcp__${server}__${tool}`;
  const named = unnamed ? { ...result, title: toolLabel(name) } : result;
  if (name === 'mcp__host__run') return toldRun(named, !unnamed);
  // Completed, the CLI calls one as well that only began.
  return name === 'mcp__host__job_start' && result.state === 'done' ? null : named;
}

const toldRows = new WeakMap<TaskResultItem, { call?: ToolItem; row: TaskResultItem | null }>();

/** The end of any other call, as what it was: the record does not say. */
function toldOf(result: TaskResultItem, call: ToolItem): TaskResultItem {
  const taskKind = isCommand(call) ? 'shell' : taskKindOf(call.tool, call.input);
  return result.taskKind === 'other' && taskKind ? { ...result, taskKind } : result;
}

/** The row of an end: the same object for the same end and command; null where none is told. */
function rowOf(result: TaskResultItem, call: ToolItem | undefined): TaskResultItem | null {
  const was = toldRows.get(result);
  if (was && was.call === call) return was.row;
  const tell = call && isOnHost(call) ? toldAs : toldOf;
  const row = call ? tell(result, call) : toldAlone(result);
  toldRows.set(result, { call, row });
  return row;
}

export interface MovedCalls {
  /** A call as it stands now: over, once the task it went on as is. */
  settled(call: ToolItem): ToolItem;
  /** A task's end as its row tells it; null where a command only began, or how it left is unknown. */
  told(result: TaskResultItem): TaskResultItem | null;
}

const NONE: MovedCalls = { settled: (call) => call, told: (result) => result };

/** Which commands of a conversation went on in the background, and what came of each. */
export function movedCallsOf(items: readonly ChatItem[]): MovedCalls {
  const results = new Map<string, TaskResultItem>();
  let isSaved = false;
  for (const item of items) {
    if (item.kind === 'task_result') results.set(item.taskId, item);
    else if (item.kind === 'tool' && item.ended) isSaved = true;
  }
  if (results.size === 0 && !isSaved) return NONE;
  const over = new Map<ToolItem, ToolItem>();
  const callOf = new Map<string, ToolItem>();
  for (const item of items) {
    if (item.kind !== 'tool') continue;
    const result = results.get(movedTo(item) ?? '') ?? results.get(callId(item));
    const word = result ?? savedWord(item);
    if (!word) continue;
    const end = isCommand(item) ? endOf(item, word) : null;
    const shown = end ? settledAs(item, end) : item;
    over.set(item, shown);
    if (result) callOf.set(result.taskId, shown);
  }
  return {
    settled: (call) => over.get(call) ?? call,
    told(result) {
      const call = callOf.get(result.taskId);
      const isOnlyBegun = call?.tool === 'mcp__host__job_start' && call.state === 'done';
      return isOnlyBegun ? null : rowOf(result, call);
    },
  };
}
