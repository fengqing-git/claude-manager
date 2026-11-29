import { Layers, Maximize2, Minimize2, Trash2, X } from 'lucide-react';
import { useEffect, useId, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useTeamJobs } from '@/ipc/queries';
import { useChatStore } from '../chatStore';
import { useIsNarrow } from '../history/useIsNarrow';
import { ChatIconButton } from '../kit/ChatButton';
import { ICON_SM } from '../kit/icons';
import { SidePanel } from '../kit/SidePanel';
import { useCardReveal } from '../team/leaderCard';
import { type PanelRow, panelRows } from '../team/panelRows';
import { TeamTaskRow } from '../team/TeamTaskRow';
import { useTeamCards } from '../team/teamCardsScope';
import type { TeamRef } from '../team/teamRefs';
import { useNow } from '../useNow';
import { Caret, TaskCard } from './TaskCard';
import styles from './TasksPanel.module.css';
import type { BackgroundTask } from './taskModel';
import { type Nested, nestTasks } from './taskNesting';
import { clearFinishedTasks, toggleTaskDetails } from './tasksActions';
import {
  closeTasksPanel,
  NO_TASKS_PANEL,
  updateTasksPanel,
  useTasksPanelStore,
} from './tasksPanelStore';

const NO_TASKS: readonly BackgroundTask[] = [];
const NO_REFS: readonly TeamRef[] = [];
const PANEL_WIDTH = 380;
/** Below this the chat has no room beside the panel, so the panel lies over it. */
const SIDE_BY_SIDE_MIN_PX = 900;
const ROWS_AT_A_TIME = 10;

/** Each list with the tasks a subagent started right under it. */
function nested(list: readonly PanelRow[]): Nested<PanelRow>[] {
  return nestTasks(list, (entry) => (entry.kind === 'task' ? entry.task : null));
}

/** Everything this session has running on the side, and what became of what ran. */
export function TasksPanel({ tabId, onClosed }: { tabId: string; onClosed: () => void }) {
  const { t } = useTranslation();
  const panel = useTasksPanelStore((state) => state.tabs[tabId] ?? NO_TASKS_PANEL);
  const all = useChatStore((state) => state.chats[tabId]?.tasks ?? NO_TASKS);
  // Tasks handed to a team are listed only on the 協作 page.
  const teamCards = useTeamCards();
  const handedOut = useChatStore((state) => state.chats[tabId]?.teamJobs ?? NO_REFS);
  const refs = teamCards ? handedOut : NO_REFS;
  const { data: jobs } = useTeamJobs();
  const [runningLimit, setRunningLimit] = useState(ROWS_AT_A_TIME);
  const [finishedLimit, setFinishedLimit] = useState(ROWS_AT_A_TIME);
  const slot = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const finishedList = useId();
  const isNarrow = useIsNarrow(slot, SIDE_BY_SIDE_MIN_PX);
  const { isOpen, isWide, isFinishedOpen, expanded, focus } = panel;

  const { running, paused, finished } = useMemo(() => {
    const rows = panelRows(all, refs, jobs);
    return {
      running: nested(rows.running),
      paused: nested(rows.paused),
      finished: nested(rows.finished),
    };
  }, [all, refs, jobs]);
  const now = useNow(isOpen && running.length > 0);

  useEffect(() => {
    if (isOpen && !focus) heading.current?.focus({ preventScroll: true });
  }, [isOpen, focus]);

  const close = () => {
    closeTasksPanel(tabId);
    onClosed();
  };

  // Lying over the conversation, the panel steps aside so the card can be seen.
  const showInChat = (job: string) => {
    if (isWide || isNarrow) close();
    useCardReveal.getState().reveal(job);
  };

  const row = ({ row: entry, depth, parent }: Nested<PanelRow>) =>
    entry.kind === 'task' ? (
      <TaskCard
        key={entry.id}
        tabId={tabId}
        task={entry.task}
        now={now}
        isExpanded={expanded.includes(entry.id)}
        focusSerial={focus?.id === entry.id ? focus.serial : null}
        onToggle={() => toggleTaskDetails(tabId, entry.id)}
        depth={depth}
        parent={parent}
      />
    ) : (
      <TeamTaskRow
        key={entry.id}
        tabId={tabId}
        row={entry}
        now={now}
        isExpanded={expanded.includes(entry.id)}
        focusSerial={focus?.id === entry.id ? focus.serial : null}
        onToggle={() => toggleTaskDetails(tabId, entry.id)}
        onShowInChat={showInChat}
      />
    );
  const finishedJobs = finished.flatMap(({ row: entry }) =>
    entry.kind === 'team' ? [entry.job.id] : [],
  );
  // A task asked for from the conversation is always among those drawn.
  const reach = (list: readonly Nested<PanelRow>[], limit: number) =>
    Math.max(limit, list.findIndex(({ row: entry }) => entry.id === focus?.id) + 1);
  const shownRunning = running.slice(0, reach(running, runningLimit));
  const shownFinished = finished.slice(0, reach(finished, finishedLimit));

  return (
    <SidePanel
      slotRef={slot}
      width={PANEL_WIDTH}
      isOpen={isOpen}
      isNarrow={isNarrow}
      isWide={isWide}
      label={t('chat.tasks.title')}
      closeLabel={t('chat.tasks.close')}
      onClose={close}
      onKeyDownCapture={(event) => {
        if (event.key !== 'Escape') return;
        event.preventDefault();
        event.stopPropagation();
        close();
      }}
    >
      <header className={styles.header}>
        <h3 ref={heading} className={styles.heading} tabIndex={-1}>
          {t('chat.tasks.title')}
        </h3>
        <ChatIconButton
          label={t('chat.tasks.clear')}
          size="small"
          isMuted
          isDisabled={finished.length === 0}
          icon={<Trash2 {...ICON_SM} />}
          onPress={() => clearFinishedTasks(tabId, finishedJobs)}
        />
        <ChatIconButton
          label={isWide ? t('chat.tasks.shrink') : t('chat.tasks.expand')}
          size="small"
          isMuted
          icon={isWide ? <Minimize2 {...ICON_SM} /> : <Maximize2 {...ICON_SM} />}
          onPress={() => updateTasksPanel(tabId, (state) => ({ ...state, isWide: !state.isWide }))}
        />
        <ChatIconButton
          label={t('chat.tasks.close')}
          keys="Esc"
          size="small"
          isMuted
          icon={<X {...ICON_SM} />}
          onPress={close}
        />
      </header>
      <div className={styles.scroller} data-task-list>
        <div className={styles.content}>
          {running.length === 0 && paused.length === 0 && finished.length === 0 && (
            <div className={styles.empty}>
              <Layers size={20} strokeWidth={1.5} aria-hidden="true" />
              <p className={styles.emptyTitle}>{t('chat.tasks.empty')}</p>
              <p className={styles.emptyLead}>{t('chat.tasks.emptyLead')}</p>
            </div>
          )}
          {running.length > 0 && (
            <section className={styles.section}>
              <h4 className={styles.sectionHeading}>
                <span className={styles.sectionLabel}>
                  {t('chat.tasks.running')}
                  <span className={styles.count}>{running.length}</span>
                </span>
              </h4>
              <ul className={styles.list}>{shownRunning.map(row)}</ul>
              {shownRunning.length < running.length && (
                <button
                  type="button"
                  className={styles.more}
                  onClick={() => setRunningLimit(shownRunning.length + ROWS_AT_A_TIME)}
                >
                  {t('chat.tasks.showMore')}
                </button>
              )}
            </section>
          )}
          {paused.length > 0 && (
            <section className={styles.section}>
              <h4 className={styles.sectionHeading}>
                <span className={styles.sectionLabel}>
                  {t('chat.tasks.paused')}
                  <span className={styles.count}>{paused.length}</span>
                </span>
              </h4>
              <ul className={styles.list}>{paused.map(row)}</ul>
            </section>
          )}
          {finished.length > 0 && (
            <section className={styles.section}>
              <h4 className={styles.sectionHeading}>
                <button
                  type="button"
                  className={styles.sectionToggle}
                  data-list-toggle
                  aria-expanded={isFinishedOpen}
                  aria-controls={finishedList}
                  onClick={() =>
                    updateTasksPanel(tabId, (state) => ({
                      ...state,
                      isFinishedOpen: !state.isFinishedOpen,
                    }))
                  }
                >
                  <Caret isOpen={isFinishedOpen} />
                  <span className={styles.sectionLabel}>
                    {t('chat.tasks.finished')}
                    <span className={styles.count}>{finished.length}</span>
                  </span>
                </button>
              </h4>
              <div id={finishedList} hidden={!isFinishedOpen}>
                <ul className={styles.list}>{shownFinished.map(row)}</ul>
                {shownFinished.length < finished.length && (
                  <button
                    type="button"
                    className={styles.more}
                    onClick={() => setFinishedLimit(shownFinished.length + ROWS_AT_A_TIME)}
                  >
                    {t('chat.tasks.showMore')}
                  </button>
                )}
              </div>
            </section>
          )}
        </div>
      </div>
    </SidePanel>
  );
}
