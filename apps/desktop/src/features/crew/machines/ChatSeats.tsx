import { useId } from 'react';
import { Meter } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewChatSeats } from '@/ipc/types';
import styles from './Machines.module.css';

/**
 * Members' conversations on this computer: every project shares them under a limit apart from the
 * person's own, and a task that finds none free waits for one.
 */
export function ChatSeats({ seats }: { seats: CrewChatSeats }) {
  const { t } = useTranslation();
  const titleId = useId();
  const { inUse, limit, waiting } = seats;
  const used = t('crewPanels.machines.chatsInUse', { inUse, limit });
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <div className={styles.head}>
        <h3 id={titleId} className={styles.title}>
          {t('crewPanels.machines.chats')}
        </h3>
      </div>
      <p className={styles.about}>{t('crewPanels.machines.chatsAbout')}</p>
      <div className={styles.chats}>
        <div className={styles.chatsLine}>
          <span className={styles.chatsUsed} aria-hidden="true">
            {used}
          </span>
          {waiting > 0 && (
            <span className={styles.chatsWaiting}>
              {t('crewPanels.machines.chatsWaiting', { count: waiting })}
            </span>
          )}
        </div>
        <Meter
          value={inUse}
          maxValue={Math.max(limit, inUse, 1)}
          valueLabel={used}
          aria-labelledby={titleId}
          className={styles.chatsMeter}
        >
          {({ percentage }) => (
            <div
              className={styles.chatsFill}
              data-full={inUse >= limit || undefined}
              style={{ width: `${percentage}%` }}
            />
          )}
        </Meter>
      </div>
    </section>
  );
}
