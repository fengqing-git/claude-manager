import { useTranslation } from 'react-i18next';
import { StatusRing } from '../people/StatusRing';
import styles from './Legend.module.css';
import type { CardState } from './model/cards';

const STATES: readonly Exclude<CardState, 'unknown'>[] = [
  'ready',
  'working',
  'resting',
  'unavailable',
  'held',
];

/** What the rings say, and the number at a card's corner. */
export function Legend() {
  const { t } = useTranslation();
  return (
    <>
      <ul className={styles.list}>
        {STATES.map((state) => (
          <li key={state} className={styles.item}>
            <StatusRing state={state} running={1} seats={2} size={14}>
              <span className={styles.tile} />
            </StatusRing>
            {t(`crewLineup.about.${state}`)}
          </li>
        ))}
      </ul>
      <p className={styles.note}>{t('crewLineup.about.seats')}</p>
      <p className={styles.note}>{t('crewLineup.about.order')}</p>
    </>
  );
}
