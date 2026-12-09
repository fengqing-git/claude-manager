// What the flow card (docs/crew.md〈流動〉) makes of a goal's flow and the tray: how long work
// waits, whether the work branch's reading is old, and which few things the person decides here.
import type { CrewBranchHealth, CrewFlow, CrewFlowStage } from '@/ipc/types';
import type { TrayEntry } from '../../model/inbox';

const MINUTE = 60_000;

/** A reading of the work branch older than this fades: it may have changed since. */
export const BRANCH_STALE_MS = 60 * MINUTE;

/** The most the card lists of what waits for the person; the needs-you list has every one. */
export const MAX_DECISIONS = 3;

/** Answers short enough to be buttons on one line, and how many of them at most. */
const MAX_OPTIONS = 2;
const MAX_OPTION_CHARS = 14;

export function isStale(branch: CrewBranchHealth, now: number): boolean {
  return now - Date.parse(branch.at) > BRANCH_STALE_MS;
}

/** Since when, on average, done work waits for the work branch; null with none waiting. */
export function waitingSince(flow: CrewFlow): string | null {
  if (flow.queue === 0 || flow.queueSince === undefined) return null;
  return Number.isFinite(Date.parse(flow.queueSince)) ? flow.queueSince : null;
}

/** The one stage that holds work up the most: the daemon lists the most stuck first. */
export function stuckStage(flow: CrewFlow): CrewFlowStage | undefined {
  return flow.stages[0];
}

/** The goal a tray entry is about, if any: an account's sign-in is every goal's. */
export function goalOfEntry(entry: TrayEntry): string | undefined {
  return entry.kind === 'task' ? entry.task.goal : (entry.item.goal ?? entry.task?.goal);
}

/** What waits for the person about `goal`, oldest first, the first few and how many more. */
export function decisionsOf(
  entries: readonly TrayEntry[],
  goal: string,
): { shown: TrayEntry[]; more: number } {
  const mine = entries.filter((entry) => goalOfEntry(entry) === goal);
  return { shown: mine.slice(0, MAX_DECISIONS), more: Math.max(0, mine.length - MAX_DECISIONS) };
}

/** The answers offered, when there are few and short ones; otherwise they are picked in full. */
export function inlineOptions(options: readonly string[] | undefined): readonly string[] | null {
  if (!options || options.length === 0 || options.length > MAX_OPTIONS) return null;
  return options.every((option) => [...option].length <= MAX_OPTION_CHARS) ? options : null;
}
