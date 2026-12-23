// ⇧⌘T, the ＋ menu's item and the menu bar's: the conversation the person closed last is taken up
// again as pressing its row in the list does, and the next time the one closed before it.
import { useEffect, useRef } from 'react';
import { SHORTCUTS, useShortcuts } from '@/app/shortcuts';
import { projectKey } from '@/features/sidebar/projectPaths';
import { type ConversationNode, isTaskRow, type SidebarTree } from '@/features/sidebar/sidebarTree';
import type { SidebarOpen } from '@/features/sidebar/useSidebarOpen';
import { useHost } from '@/ipc/DaemonProvider';
import { type ClosedConversation, useClosedConversations } from './closedConversations';
import { isInListField } from './listFocus';

const NONE: readonly ClosedConversation[] = [];

const NOTHING: ReadonlySet<string> = new Set();

/** The one to open: not one a tab has, nor one of `opening`, whose tab is still to come. */
function lastClosed(
  closed: readonly ClosedConversation[],
  tree: SidebarTree,
  opening = NOTHING,
): ClosedConversation | undefined {
  return closed.findLast(({ session }) => {
    if (opening.has(session)) return false;
    const node = tree.byKey.get(session);
    return node === undefined || isTaskRow(node) || node.tab === null;
  });
}

/** The row of one the list does not have, as before it has read of it. */
function rowOf({ session, cwd }: ClosedConversation): ConversationNode {
  return {
    kind: 'conversation',
    key: session,
    session,
    tab: null,
    indexed: null,
    project: projectKey(cwd),
    projectPath: cwd,
    isLinuxOnly: false,
    children: [],
  };
}

/** Takes the last closed conversation up again; null while there is none. */
export function useReopenClosed(
  slot: number,
  tree: SidebarTree,
  opener: Pick<SidebarOpen, 'open'>,
): (() => void) | null {
  const host = useHost();
  const canReopen = useClosedConversations(
    (state) => lastClosed(state[slot] ?? NONE, tree) !== undefined,
  );
  // Looked up before their tabs open: pressed again meanwhile, it goes on to the one before.
  const opening = useRef(new Set<string>());

  const reopen = () => {
    const closed = useClosedConversations.getState()[slot] ?? NONE;
    const last = lastClosed(closed, tree, opening.current);
    if (!last) return;
    const { session } = last;
    // Out of the list's search or a title being changed, the keyboard goes along.
    const active = document.activeElement;
    if (isInListField() && active instanceof HTMLElement) active.blur();
    const row = tree.byKey.get(session);
    opening.current.add(session);
    // Open elsewhere and left there, it stays the one to open.
    void opener
      .open(row?.kind === 'conversation' ? row : rowOf(last))
      .finally(() => opening.current.delete(session));
  };
  useShortcuts([{ shortcut: SHORTCUTS.reopenTab, run: reopen }]);

  useEffect(() => {
    void host.setCanReopen(canReopen).catch(() => {});
  }, [host, canReopen]);
  // Away from the account's page, the menu bar has none to open either.
  useEffect(
    () => () => {
      void host.setCanReopen(false).catch(() => {});
    },
    [host],
  );
  return canReopen ? reopen : null;
}
