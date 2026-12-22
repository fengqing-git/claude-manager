import { useShallow } from 'zustand/react/shallow';
import type { InstanceView } from '@/ipc/types';
import styles from './BackgroundSessions.module.css';
import { TerminalView } from './TerminalView';
import { useTerminalStore } from './terminalStore';

/**
 * Starts the sessions of tabs out of sight: opened there, such as a sub-session Claude started, or
 * left before they were up. A session starts only once its terminal has a size, so each is laid
 * out here, unseen and unreachable, the size of the conversation's own area, until it has started.
 * One the background service held waits its turn to attach instead (`hostRestore.ts`).
 */
export function BackgroundSessions({ view }: { view: InstanceView }) {
  const { slot } = view.instance;

  const starting = useTerminalStore(
    useShallow((state) =>
      (state.order[slot] ?? []).flatMap((tabId) => {
        const tab = state.tabs[tabId];
        const isStarting = tab?.phase === 'connecting' && (tab.isBackground || !tab.held);
        return isStarting && state.active[slot] !== tabId ? [tab] : [];
      }),
    ),
  );
  if (starting.length === 0) return null;
  return (
    <div className={styles.offstage} aria-hidden="true" inert>
      {starting.map((tab) => (
        <div key={tab.id} className={styles.layer}>
          <TerminalView tab={tab} view={view} />
        </div>
      ))}
    </div>
  );
}
