import { useTranslation } from 'react-i18next';
import { valueWords, windowLabel } from './barWords';
import styles from './CardQuota.module.css';
import { QuotaTrack } from './QuotaTrack';
import type { QuotaBar } from './quotaBars';

/** A card's usage: a line for each window that matters. Decorative: the card's name says it. */
export function CardQuota({ bars }: { bars: readonly QuotaBar[] }) {
  const { t } = useTranslation();
  return (
    <span className={styles.quota} aria-hidden="true">
      {bars.map((bar) => (
        <span key={bar.key} className={styles.window} data-tone={bar.tone}>
          <span className={styles.label} data-fits="">
            {windowLabel(t, bar)}
          </span>
          <QuotaTrack bar={bar} />
          <span className={styles.value}>{valueWords(t, bar)}</span>
        </span>
      ))}
    </span>
  );
}
