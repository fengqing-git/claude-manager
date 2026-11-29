import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import conversation from './Conversation.module.css';
import styles from './ConversationSkeleton.module.css';

/**
 * What a conversation with 監工 will look like while it is read: one exchange in quiet bars, the
 * person's words on the right and 監工's answer under its tile, where the rows will stand.
 */
export function TranscriptSkeleton() {
  const { t } = useTranslation();
  return (
    <div className={styles.transcript} role="status" aria-label={t('teams.lead.loading')}>
      <div className={styles.column} aria-hidden="true">
        <span className={styles.bubble} />
        <span className={styles.head}>
          <span className={styles.tile} />
          <span className={styles.name} />
        </span>
        <span className={styles.lines}>
          <span style={{ width: '92%' }} />
          <span style={{ width: '78%' }} />
          <span style={{ width: '54%' }} />
        </span>
      </div>
    </div>
  );
}

/** The middle of 對話 while the team's goals are read: a head, the exchange, the box. */
export function ConversationSkeleton() {
  return (
    <section className={classNames(conversation.panel, styles.panel)} aria-busy="true">
      <div className={conversation.head}>
        <span className={styles.title} />
        <span className={styles.chip} />
      </div>
      <div className={classNames(conversation.conversation, styles.inset)}>
        <TranscriptSkeleton />
      </div>
      <div className={conversation.composerSlot}>
        <span className={styles.composer} />
      </div>
    </section>
  );
}
