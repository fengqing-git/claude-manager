// A command run on the person's computer answers with a headline of how it ended
// (`cm-hostctl`, tools/shell.rs), and is no failed call to Claude Code whatever came of it.
import type { ToolChild } from '../chatModel';

const RUN_ENDED = /^(?:exit code (-?\d+)|killed by signal|timed out after)/;
const JOB_EXITED = /^job \S+: exited with code (-?\d+)/;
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

/** Whether a command on the computer, or the job a call asked after, ended and failed. */
export function hasFailedOnHost({ tool, state, input, output }: ToolChild): boolean {
  if (state !== 'done') return false;
  if (tool === 'mcp__host__job_read') return (JOB_EXITED.exec(output)?.[1] ?? '0') !== '0';
  const ended = tool === 'mcp__host__run' ? RUN_ENDED.exec(output) : null;
  if (!ended || ended[1] === '0') return false;
  return ended[1] !== '1' || !endsInALook(input);
}
