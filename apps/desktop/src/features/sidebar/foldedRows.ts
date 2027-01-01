// What is open among the rows folded away under a project or a conversation.
import type { TabActivity } from '@/features/claudeChat/tabActivity';
import { isLiveTab, isTaskRow, type SidebarNode, tabsOf } from './sidebarTree';
import type { BackgroundRun } from './useBackgroundRuns';

export interface FoldedRows {
  /** How many of them are open; one with its terminal beside it is one. */
  count: number;
  tabs: readonly string[];
  /** What those are up to that the background service runs with no tab here: a phone's, say. */
  runs: readonly (TabActivity | null)[];
}

export const NOTHING_FOLDED: FoldedRows = { count: 0, tabs: [], runs: [] };

export function foldedRows(
  nodes: readonly SidebarNode[],
  runs: ReadonlyMap<string, Pick<BackgroundRun, 'activity'>>,
): FoldedRows {
  const tabs: string[] = [];
  const running: (TabActivity | null)[] = [];
  let count = 0;
  for (const node of nodes) {
    if (isTaskRow(node)) continue;
    // A live tab tells of itself, as on its own row.
    const isLive = node.tab !== null && isLiveTab(node.tab);
    const session = node.kind === 'conversation' && !isLive ? node.session : null;
    const run = session === null ? undefined : runs.get(session);
    const open = tabsOf(node);
    tabs.push(...open.map(({ id }) => id));
    if (run) running.push(run.activity);
    if (open.length > 0 || run) count += 1;
  }
  return { count, tabs, runs: running };
}
