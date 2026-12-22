import { useEffect, useRef, useState } from 'react';
import { desktopStatusesOf } from '@/features/accounts/desktop/desktopStatuses';
import { endedSession } from '@/features/claudeChat/ownSession';
import { duplicateConversation } from '@/features/terminal/conversationActions';
import { useEngineRefusal } from '@/features/terminal/hostRefusal';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor } from '@/ipc/desktopApp';
import type { InstanceView, OpenConversation } from '@/ipc/types';
import { hasGoneToDesktop, openPlacesFor } from './goneToDesktop';

/**
 * Takes the conversation of a tab that ended, or could not start, up again. While the account's
 * Claude Desktop is open, it may have the conversation open too: the person decides first, as
 * from the list. One that went there, or that never started here, is asked about whatever this
 * window knows, as another Claude Manager may show that Claude Desktop.
 */
export function useTakeBack(view: InstanceView, tab: TerminalTab, reopen: () => void) {
  const client = useDaemon();
  const statuses = desktopStatusesOf(desktopAppFor(useHost()));
  // Heard from before the first press on.
  useEffect(() => statuses.subscribe(() => {}), [statuses]);
  const [places, setPlaces] = useState<readonly OpenConversation[] | null>(null);
  const [isChecking, setChecking] = useState(false);
  const isRefused = useEngineRefusal(tab) !== null;
  // An answer after the tab went off the screen starts nothing.
  const isShown = useRef(true);
  useEffect(() => {
    isShown.current = true;
    return () => {
      isShown.current = false;
    };
  }, []);

  const request = async () => {
    const { id } = view.instance;
    const session = endedSession(tab);
    const mayBeThere =
      view.status.state.kind === 'running' &&
      (tab.phase === 'failed' ||
        isRefused ||
        hasGoneToDesktop(tab) ||
        statuses.get(id)?.phase === 'running');
    if (!session || !mayBeThere) {
      reopen();
      return;
    }
    if (isChecking) return;
    setChecking(true);
    const open = await openPlacesFor(client, id, session, tab);
    if (!isShown.current) return;
    setChecking(false);
    if (open.length === 0) reopen();
    else setPlaces(open);
  };

  return {
    request: () => void request(),
    isChecking,
    /** Where it is open, while the person decides; null otherwise. */
    places,
    fork: () => {
      const session = endedSession(tab);
      setPlaces(null);
      if (session) duplicateConversation(tab.id, session);
    },
    takeOver: () => {
      setPlaces(null);
      reopen();
    },
    dismiss: () => setPlaces(null),
  };
}
