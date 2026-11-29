import { UsersRound } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useHostAgents, useInstances } from '@/ipc/queries';
import { useFormat } from '@/lib/useFormat';
import styles from './EligibleFaces.module.css';
import { EntryFace } from './EntryFace';
import { eligibleEntries } from './eligibility';
import { type Eligible, isOpenToAnyone } from './orderModel';

const SHOWN = 3;

/**
 * Who may take a task, in a glance: up to three faces overlapping, then how many more; or
 * 「不限」 when anyone may. The names are read out in full.
 */
export function EligibleFaces({
  eligibility,
  withNames = false,
  isOnly = false,
}: {
  eligibility: Eligible;
  /** Names beside the faces, where there is room for them. */
  withNames?: boolean;
  /** The names say they are the only ones: 「限 Personal」. */
  isOnly?: boolean;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  if (isOpenToAnyone(eligibility)) {
    return (
      <span className={styles.anyone}>
        <UsersRound aria-hidden="true" />
        <span aria-hidden="true">{t('teamOrders.row.anyone')}</span>
        <span className="visually-hidden">{t('teamOrders.row.anyoneSpoken')}</span>
      </span>
    );
  }
  const entries = eligibleEntries(eligibility, instances, agents, t);
  const names = format.list(entries.map((entry) => entry.name));
  const extra = entries.length - SHOWN;
  return (
    <span className={styles.who}>
      <span className={styles.faces} aria-hidden="true">
        {entries.slice(0, SHOWN).map((entry) => (
          <span key={entry.key} className={styles.face}>
            <EntryFace entry={entry} />
          </span>
        ))}
        {extra > 0 && <span className={styles.more}>+{extra}</span>}
      </span>
      {withNames ? (
        <span className={styles.names} aria-hidden="true">
          {isOnly ? t('teamOrders.detail.onlyFor', { names }) : names}
        </span>
      ) : null}
      <span className="visually-hidden">{t('teamOrders.row.eligibleSpoken', { names })}</span>
    </span>
  );
}
