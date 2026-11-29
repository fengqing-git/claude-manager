import type { ChatItem, ToolItem } from '../chatModel';
import { isAllRefused, isRefused } from '../toolActivity';
import { isReadOnlyTool } from '../toolSummary';

export type ThinkingEntry = Extract<ChatItem, { kind: 'thinking' }>;
export type ToolEntry = ToolItem | ThinkingEntry;

/** One row of a run of calls. */
export type RunPart =
  | { kind: 'call'; id: string; tool: ToolItem }
  /**
   * Calls side by side that share one line: those that only look, or those the worktree's
   * isolation refused (`isExplained`: the line is the reason, not what they would have done).
   */
  | {
      kind: 'group';
      id: string;
      entries: readonly ToolEntry[];
      tools: readonly ToolItem[];
      isExplained: boolean;
    }
  | { kind: 'thinking'; id: string; entry: ThinkingEntry };

type Share = 'look' | 'refused';
type Shared = { share: Share; entries: ToolEntry[]; tools: ToolItem[] };

function shareOf(tool: ToolItem): Share | null {
  if (isReadOnlyTool(tool.tool)) return 'look';
  return isRefused(tool) ? 'refused' : null;
}

function groupOf({ share, entries, tools }: Shared): RunPart {
  return {
    kind: 'group',
    id: tools[0]?.id ?? entries[0]?.id ?? '',
    entries,
    tools,
    isExplained: share === 'refused' || isAllRefused(tools),
  };
}

function thinkingOf(entry: ThinkingEntry): RunPart {
  return { kind: 'thinking', id: entry.id, entry };
}

/** A run told on one line, whatever its calls do. */
export function oneLine(entries: readonly ToolEntry[]): RunPart {
  const tools = entries.filter((entry): entry is ToolItem => entry.kind === 'tool');
  return {
    kind: 'group',
    id: tools[0]?.id ?? entries[0]?.id ?? '',
    entries,
    tools,
    isExplained: isAllRefused(tools),
  };
}

/**
 * The rows of a run: every call that does something has its own; calls that only look share one
 * line, and so do calls that were refused. Thinking between two calls of one line stays in it, as
 * does thinking after the last call of the run, so a line does not come and go between calls.
 */
export function splitRun(entries: readonly ToolEntry[]): RunPart[] {
  const parts: RunPart[] = [];
  let open: Shared | null = null;
  let held: ThinkingEntry[] = [];
  for (const entry of entries) {
    if (entry.kind === 'thinking') {
      held.push(entry);
      continue;
    }
    const share = shareOf(entry);
    if (open !== null && share === open.share) {
      open.entries.push(...held, entry);
      open.tools.push(entry);
    } else {
      if (open !== null) parts.push(groupOf(open));
      parts.push(...held.map(thinkingOf));
      open = share ? { share, entries: [entry], tools: [entry] } : null;
      if (!share) parts.push({ kind: 'call', id: entry.id, tool: entry });
    }
    held = [];
  }
  if (open !== null) parts.push(groupOf({ ...open, entries: [...open.entries, ...held] }));
  else parts.push(...held.map(thinkingOf));
  return parts;
}
