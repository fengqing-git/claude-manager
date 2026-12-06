import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import { noteShort, spanWords, valueWords, windowLabel } from './barWords';
import styles from './CardQuota.module.css';
import { QuotaTrack } from './QuotaTrack';
import type { CardWindows, QuotaBar } from './quotaBars';

function Column({ bar, now, isBare }: { bar: QuotaBar; now: number; isBare: boolean }) {
  const { t } = useTranslation();
  const format = useFormat();
  return (
    <span className={styles.window} data-tone={bar.tone} data-stale={bar.isStale || undefined}>
      <span className={styles.head}>
        <span className={styles.label} data-fits="">
          {isBare ? spanWords(t, bar.span) : windowLabel(t, bar)}
        </span>
        <span className={styles.value}>{valueWords(t, bar)}</span>
      </span>
      <QuotaTrack bar={bar} className={styles.gauge} />
      <span className={styles.reset} data-fits="">
        {noteShort(t, bar, now, format.locale, (at) => format.relative(at, now))}
      </span>
    </span>
  );
}

/**
 * A card's usage: its short and long windows side by side with when each resets, and any other
 * window nearly full below them. A stale reading is all grey and says when it was read where its
 * reset would be. Decorative: the card's name says it.
 */
export function CardQuota({ windows, now }: { windows: CardWindows; now: number }) {
  const { t } = useTranslation();
  if (windows.main.length === 0) return null;
  const [first, second] = windows.main;
  // Both of one model group: named once over the two, so neither label is cut short.
  const group = first && second && first.name === second.name ? first.name : null;
  return (
    <span className={styles.quota} aria-hidden="true">
      {group && (
        <span
          className={styles.group}
          data-fits=""
          data-stale={windows.main.every((bar) => bar.isStale) || undefined}
        >
          {group}
        </span>
      )}
      <span className={styles.columns}>
        {windows.main.map((bar) => (
          <Column key={bar.key} bar={bar} now={now} isBare={group !== null} />
        ))}
      </span>
      {windows.extra.map((bar) => (
        <span
          key={bar.key}
          className={styles.line}
          data-tone={bar.tone}
          data-stale={bar.isStale || undefined}
        >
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
