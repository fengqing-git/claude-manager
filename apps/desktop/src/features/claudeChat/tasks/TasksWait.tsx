import { ChevronRight } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Collapse } from '@/lib/motion/Collapse';
import { Tooltip } from '@/ui/Tooltip';
import { useChatStore } from '../chatStore';
import { ICON_SM } from '../kit/icons';
import { TabActivityMark } from '../TabActivityMark';
import { tabActivityOf } from '../tabActivity';
import { runningCount } from './panelTasks';
import styles from './TasksWait.module.css';

/** The gap between the transcript column's children (ChatTranscript.module.css). */
const COLUMN_GAP = '12px';

export interface TasksWaitProps {
  tabId: string;
  /** Shows them, where there is a place to. */
  onOpen?: () => void;
  /** No space is left under the conversation: it opens its own, and folds it away. */
  takesRoom?: boolean;
}

/**
 * Under a conversation whose turn ended while background tasks still run: how many it waits for,
 * with the tab's own mark. It stands in the space the conversation leaves at its end, so nothing
 * moves as it comes and goes.
 */
export function TasksWait({ tabId, onOpen, takesRoom = false }: TasksWaitProps) {
  const { t } = useTranslation();
  const running = useChatStore((state) => {
    const chat = state.chats[tabId];
    const isBetweenTurns =
      chat?.phase === 'active' && !chat.isRunning && chat.compactingSince === null;
    return isBetweenTurns ? runningCount(chat.tasks) : 0;
  });
  // A subagent in the background may ask for something: then it is the person who is waited for.
  const isAwaiting = useChatStore((state) => tabActivityOf(state.chats[tabId]) === 'waiting');
  const words = (
    <>
      <TabActivityMark activity={isAwaiting ? 'waiting' : 'tasks'} />
      <span className={styles.text}>
        {isAwaiting ? t('chat.statusAwaiting') : t('chat.statusTasks', { count: running })}
      </span>
    </>
  );
  const line = (
    <div className={styles.wait} role="status" data-takes-room={takesRoom || undefined}>
      {onOpen ? (
        <Tooltip content={t('chat.tasks.lineOpen')} placement="top">
          <Button className={styles.line} onPress={onOpen}>
            {words}
            <ChevronRight {...ICON_SM} />
          </Button>
        </Tooltip>
      ) : (
        <span className={styles.line}>{words}</span>
      )}
    </div>
  );
  if (!takesRoom) return running > 0 ? line : null;
  return (
    <Collapse isOpen={running > 0} gap={COLUMN_GAP}>
      {line}
    </Collapse>
  );
}
