import { Layers } from 'lucide-react';
import { useEffect, useRef } from 'react';
import { ToggleButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useTeamJobs } from '@/ipc/queries';
import { Tooltip } from '@/ui/Tooltip';
import { useChatStore } from '../chatStore';
import { isShown } from '../kit/isShown';
import { runningCount } from '../team/panelRows';
import { useTeamCards } from '../team/teamCardsScope';
import type { TeamRef } from '../team/teamRefs';
import styles from './TasksButton.module.css';
import type { BackgroundTask } from './taskModel';
import { toggleTasksPanel } from './tasksActions';
import { useTasksPanelStore } from './tasksPanelStore';

const NO_TASKS: readonly BackgroundTask[] = [];
const NO_REFS: readonly TeamRef[] = [];

/**
 * Opens the tab's background tasks; while any run, it says how many. Ctrl+Shift+B does the same.
 * On the 協作 page a task a member works on counts while it works; a paused one waits for the
 * person.
 */
export function TasksButton({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const phase = useChatStore((state) => state.chats[tabId]?.phase);
  const pane = useChatStore((state) => state.chats[tabId]?.pane);
  const tasks = useChatStore((state) => state.chats[tabId]?.tasks ?? NO_TASKS);
  const teamCards = useTeamCards();
  const handedOut = useChatStore((state) => state.chats[tabId]?.teamJobs ?? NO_REFS);
  const { data: jobs } = useTeamJobs();
  const running = runningCount(tasks, teamCards ? handedOut : NO_REFS, jobs);
  const isPanelOpen = useTasksPanelStore((state) => state.tabs[tabId]?.isOpen === true);
  const button = useRef<HTMLButtonElement>(null);
  const isActive = phase === 'active';
  const isShowingChat = pane === 'chat';

  useEffect(() => {
    if (!isActive) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.ctrlKey || !event.shiftKey || event.metaKey || event.altKey) return;
      if (event.code !== 'KeyB' || !isShown(button.current)) return;
      event.preventDefault();
      event.stopPropagation();
      toggleTasksPanel(tabId, isShowingChat);
    };
    window.addEventListener('keydown', onKeyDown, { capture: true });
    return () => window.removeEventListener('keydown', onKeyDown, { capture: true });
  }, [isActive, isShowingChat, tabId]);

  if (!isActive) return null;
  const label =
    running > 0 ? t('chat.tasks.openRunning', { count: running }) : t('chat.tasks.open');
  return (
    <Tooltip content={label} shortcut="⌃⇧B">
      <ToggleButton
        ref={button}
        className={styles.button}
        aria-label={label}
        data-running={running > 0 || undefined}
        isSelected={isPanelOpen && isShowingChat}
        onChange={() => toggleTasksPanel(tabId, isShowingChat)}
      >
        {running > 0 ? (
          <>
            <span className={styles.ring} aria-hidden="true" />
            <span className={styles.count} aria-hidden="true">
              {running}
            </span>
          </>
        ) : (
          <Layers aria-hidden="true" />
        )}
      </ToggleButton>
    </Tooltip>
  );
}
