import { Check, ChevronRight, CircleAlert, Square } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { formatElapsed } from '../format';
import { ICON_SM } from '../kit/icons';
import styles from './TaskResultRow.module.css';
import { exitOf, type TaskKind } from './taskModel';
import { showTasks } from './tasksActions';

export type TaskResultItem = Extract<ChatItem, { kind: 'task_result' }>;
type EndState = TaskResultItem['state'];

const KIND_KEYS = {
  agent: 'chat.tasks.kindAgent',
  shell: 'chat.tasks.kindShell',
  monitor: 'chat.tasks.kindMonitor',
  workflow: 'chat.tasks.kindWorkflow',
  other: 'chat.tasks.kindOther',
} as const satisfies Record<TaskKind, string>;

const ENDED_KEYS = {
  done: 'chat.tasks.endedDone',
  failed: 'chat.tasks.endedFailed',
  stopped: 'chat.tasks.endedStopped',
} as const satisfies Record<EndState, string>;

const ICONS = { done: Check, failed: CircleAlert, stopped: Square } satisfies Record<
  EndState,
  unknown
>;

/** Stands where the title goes while its sentence is translated. No translation contains it. */
const SLOT = '';

/**
 * Where a background task ended, as one quiet line of the conversation; it opens the task, unless
 * the panel has none to open, as for a conversation read from its record.
 */
export function TaskResultRow({ tabId, item }: { tabId: string; item: TaskResultItem }) {
  const { t } = useTranslation();
  const isListed = useChatStore(
    (state) => state.chats[tabId]?.tasks.some((task) => task.id === item.taskId) ?? false,
  );
  const title = item.title || t('chat.tasks.untitled');
  const sentence = t(ENDED_KEYS[item.state], { kind: t(KIND_KEYS[item.taskKind]), title: SLOT });
  const at = sentence.indexOf(SLOT);
  const exitCode = item.exitCode ?? exitOf(item.summary)?.code;
  const Icon = ICONS[item.state];
  const line = (
    <>
      <Icon {...ICON_SM} className={styles.icon} />
      {/* Only the title gives way when the line runs out of room; the words around it stay. */}
      <span className={styles.text}>
        {at < 0 ? (
          sentence
        ) : (
          <>
            <span className={styles.words}>{sentence.slice(0, at)}</span>
            <span className={styles.title} title={title}>
              {title}
            </span>
            <span className={styles.words}>{sentence.slice(at + SLOT.length)}</span>
          </>
        )}
      </span>
      {exitCode !== undefined && (
        <span className={styles.exit}>{t('chat.tasks.exitCode', { code: exitCode })}</span>
      )}
      {item.durationMs !== null && (
        <span className={styles.time}>{formatElapsed(item.durationMs)}</span>
      )}
    </>
  );
  const row = { className: styles.row, 'data-state': item.state, 'data-item-id': item.id };
  if (!isListed) return <div {...row}>{line}</div>;
  return (
    <button type="button" {...row} onClick={() => showTasks(tabId, [item.taskId])}>
      {line}
      <span className="visually-hidden">{t('chat.tasks.lineOpen')}</span>
      <ChevronRight {...ICON_SM} className={styles.chevron} />
    </button>
  );
}
