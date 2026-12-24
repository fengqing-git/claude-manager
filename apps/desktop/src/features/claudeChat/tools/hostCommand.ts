// A command run on the person's computer answers with a headline of how it ended
// (`cm-hostctl`, tools/shell.rs), and is no failed call to Claude Code whatever came of it.
import type { ToolChild } from '../chatModel';
import { leftWithOne } from './leftWithOne';

/** What the CLI puts before the start of an answer too long to give whole; the rest is in a file. */
const CUT_SHORT = /^<persisted-output>\nOutput too large[^\n]*\n\nPreview[^\n]*\n/;
/** What it says in place of one that costs too much to read: nothing of the answer is there. */
const NOT_GIVEN = /^Error: result \([^)\n]*\) exceeds maximum allowed tokens\b/;
const RUN_ENDED = /^(?:exit code (-?\d+)(?!\S)|killed by signal|timed out after)/;
const JOB_RUNNING = /^job \S+: running\b/;
const JOB_ENDED = /^job \S+: (?:exited with code (-?\d+)|killed by signal (\d+)|stopped\b|ended\b)/;
/** HUP, INT, KILL and TERM: a job that ended by one was told to. Any other signal is a crash. */
const STOP_SIGNALS: readonly number[] = [1, 2, 9, 15];
/** The shell around a detached job tells of a signal its command ended by as this and its number. */
const BY_SIGNAL = 128;
/** The CLI's answers for a call it waits for no longer: it may run on, or still wait its turn. */
const LEFT_RUNNING =
  /^MCP tool "[^"\n]+" (?:is still running after [\d.]+ ?s\. It )?was moved to the background as task ([\w-]+)/;
/** The same of a command in the account's own Linux: the last line, after what it had written. */
const LEFT_IN_LINUX =
  /^Command (?:running in background with ID: |(?:did not complete within its [^()]{1,40} timeout and )?was moved to the background \(ID: |was manually backgrounded by user with ID: )([\w-]+)/;

/** The computer's own words, from its headline on; the record keeps a line break before them. */
const answerOf = (output: string) => output.trimStart().replace(CUT_SHORT, '');

const HOST_COMMANDS = ['mcp__host__run', 'mcp__host__job_start'];

/** Whether a call runs a command on the computer itself, not in the account's own Linux. */
export const isOnHost = ({ tool }: Pick<ToolChild, 'tool'>) => HOST_COMMANDS.includes(tool);
/** Whether a call runs a command, which the CLI may move to the background. */
export const isCommand = (item: ToolChild) => item.tool === 'Bash' || isOnHost(item);

/** The task a command went on as when the CLI moved it to the background; null for any other. */
export function movedTo({ tool, state, output }: ToolChild): string | null {
  if (state !== 'done') return null;
  if (tool === 'Bash') {
    const last = output.trimEnd();
    return LEFT_IN_LINUX.exec(last.slice(last.lastIndexOf('\n') + 1))?.[1] ?? null;
  }
  return (HOST_COMMANDS.includes(tool) && LEFT_RUNNING.exec(output)?.[1]) || null;
}

/** Whether a command went on in the background, over by now or not. */
export function wasMoved(item: ToolChild): boolean {
  return item.isBack === true || movedTo(item) !== null;
}

/** Whether the CLI moved a command to the background, and nothing has said yet how it ended. */
export function isLeftRunning(item: ToolChild): boolean {
  return !item.isBack && movedTo(item) !== null;
}

/** The words a command on the computer answers with once it is over, however it left. */
export function saysHowItLeft(output: string): boolean {
  return RUN_ENDED.test(answerOf(output));
}

/** Whether the CLI put its own words in place of an answer: they are for Claude to go by. */
export const isNotGiven = (output: string) => NOT_GIVEN.test(output.trimStart());

/** Whether a command on the computer is over, and nothing of what it answered is here. */
export function isAnswerLost({ tool, state, output, isBack }: ToolChild): boolean {
  if (tool !== 'mcp__host__run' || state !== 'done' || saysHowItLeft(output)) return false;
  return isBack === true || isNotGiven(output);
}

/** How a command on the computer left, by what it answered and what the line ran. */
function howItLeft({ input, output }: ToolChild): 'done' | 'failed' | 'unknown' {
  const ended = RUN_ENDED.exec(answerOf(output));
  if (!ended) return 'unknown';
  if (ended[1] === '0') return 'done';
  const command = (input as { command?: unknown } | null)?.command;
  return ended[1] === '1' && typeof command === 'string' ? leftWithOne(command) : 'failed';
}

/** Whether a command on the computer is over, and nobody can say whether it failed. */
export function isEndUntold(item: ToolChild): boolean {
  if (item.tool !== 'mcp__host__run' || item.state !== 'done') return false;
  return isAnswerLost(item) || (saysHowItLeft(item.output) && howItLeft(item) === 'unknown');
}

/** The exit code in those words; none for one that was cut short. */
export function exitCodeOnHost(output: string): number | undefined {
  const code = RUN_ENDED.exec(answerOf(output))?.[1];
  return code === undefined ? undefined : Number(code);
}

export type HostJobState = 'running' | 'done' | 'failed' | 'stopped';

/** How the job a call asked after stood when it answered; null for any other call. */
export function hostJobState({ tool, state, output }: ToolChild): HostJobState | null {
  if (tool !== 'mcp__host__job_read' || state !== 'done') return null;
  const answer = answerOf(output);
  if (JOB_RUNNING.test(answer)) return 'running';
  const ended = JOB_ENDED.exec(answer);
  if (!ended) return null;
  const [, code, signal] = ended;
  if (code === '0') return 'done';
  // With neither, the job is gone and left no word of how: it did not end by itself.
  if (code === undefined && signal === undefined) return 'stopped';
  const by = signal === undefined ? Number(code) - BY_SIGNAL : Number(signal);
  return STOP_SIGNALS.includes(by) ? 'stopped' : 'failed';
}

/** Whether the job on the computer that a call asked after was stopped before it was done. */
export function wasStoppedOnHost(item: ToolChild): boolean {
  return hostJobState(item) === 'stopped';
}

/** Whether a command on the computer, or the job a call asked after, ended and failed. */
export function hasFailedOnHost(item: ToolChild): boolean {
  if (item.state !== 'done') return false;
  if (item.tool === 'mcp__host__job_read') return hostJobState(item) === 'failed';
  return item.tool === 'mcp__host__run' && howItLeft(item) === 'failed';
}
