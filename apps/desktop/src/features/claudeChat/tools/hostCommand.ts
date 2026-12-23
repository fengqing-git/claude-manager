// A command run on the person's computer answers with a headline of how it ended
// (`cm-hostctl`, tools/shell.rs), and is no failed call to Claude Code whatever came of it.
import type { ToolChild } from '../chatModel';

const RUN_ENDED = /^(?:exit code (-?\d+)|killed by signal|timed out after)/;
const JOB_RUNNING = /^job \S+: running\b/;
const JOB_ENDED = /^job \S+: (?:exited with code (-?\d+)|killed by signal (\d+)|stopped\b|ended\b)/;
/** HUP, INT, KILL and TERM: a job that ended by one was told to. Any other signal is a crash. */
const STOP_SIGNALS: readonly number[] = [1, 2, 9, 15];
/** The shell around a detached job tells of a signal its command ended by as this and its number. */
const BY_SIGNAL = 128;
/** The CLI's answer for a call it waits for no longer: it may run on, or still wait its turn. */
const LEFT_RUNNING =
  /^MCP tool "[^"\n]+" is still running after \d+ ?s\. It was moved to the background\b/;
const QUOTED = /'[^']*'|"(?:[^"\\]|\\.)*"|\\./gs;
/** Left with 1, these found nothing or found a difference: an answer, not a failure. */
const LOOKS =
  /^(?:\w+=\S*\s+)*(?:\S*\/)?(?:[efp]?grep|rg|ag|findstr|diff|cmp|test|\[|which|git\s+(?:-C\s+\S+\s+)?(?:grep|diff))(?:\s|$)/;

/** Whether the exit code of a command line is that of something that only looks. */
function endsInALook(input: unknown): boolean {
  const command = (input as { command?: unknown } | null)?.command;
  if (typeof command !== 'string') return false;
  const last = command
    .trim()
    .replace(QUOTED, 'q')
    .split(/[|&;\n]+/)
    .at(-1);
  return last !== undefined && LOOKS.test(last.trim());
}

/** Whether the CLI moved a command on the computer to the background before it was over. */
export function isLeftRunning({ tool, state, output }: ToolChild): boolean {
  if (tool !== 'mcp__host__run' && tool !== 'mcp__host__job_start') return false;
  return state === 'done' && LEFT_RUNNING.test(output);
}

export type HostJobState = 'running' | 'done' | 'failed' | 'stopped';

/** How the job a call asked after stood when it answered; null for any other call. */
export function hostJobState({ tool, state, output }: ToolChild): HostJobState | null {
  if (tool !== 'mcp__host__job_read' || state !== 'done') return null;
  if (JOB_RUNNING.test(output)) return 'running';
  const ended = JOB_ENDED.exec(output);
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
  const { tool, state, input, output } = item;
  if (state !== 'done') return false;
  if (tool === 'mcp__host__job_read') return hostJobState(item) === 'failed';
  const ended = tool === 'mcp__host__run' ? RUN_ENDED.exec(output) : null;
  if (!ended || ended[1] === '0') return false;
  return ended[1] !== '1' || !endsInALook(input);
}
