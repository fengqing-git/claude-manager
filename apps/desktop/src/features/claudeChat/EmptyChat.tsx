import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import styles from './EmptyChat.module.css';
import { useIsNarrow } from './history/useIsNarrow';
import { CompanyAnnouncement } from './org/CompanyAnnouncement';
import { ChatLists } from './worktree/WorktreeList';

/** Under this the lists give up their side-by-side layout. */
const NARROW_PX = 640;

/**
 * The first thing a new tab shows: a question, what the organization announces, and what came
 * before. Where the session runs and whether it gets a worktree are in the row under the box.
 */
export function EmptyChat({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const inner = useRef<HTMLDivElement>(null);
  const isNarrow = useIsNarrow(inner, NARROW_PX);
  return (
    <div className={styles.empty}>
      <div ref={inner} className={styles.inner}>
        <h3 className={styles.greeting}>{t('chat.emptyTitle')}</h3>
        <CompanyAnnouncement tabId={tabId} className={styles.announcement} />
        <ChatLists tabId={tabId} isNarrow={isNarrow} />
      </div>
    </div>
  );
}
