import type { CSSProperties } from 'react';
import { useTranslation } from 'react-i18next';
import styles from './Countdown.module.css';
import { countdownOf } from './grantText';

/** When screen readers say how long is left; every second would be too much. */
const SPOKEN = [10, 30] as const;

/** The last seconds stand out. */
const SOON = 10;

/** The time left to answer, in words and as a ring that runs out. `left` and `of` in seconds. */
export function Countdown({ id, left, of }: { id: string; left: number; of: number }) {
  const { t } = useTranslation();
  const spoken = SPOKEN.find((seconds) => left <= seconds);
  const style = { '--_left': Math.min(1, left / of) } as CSSProperties;
  return (
    <span className={styles.countdown} data-soon={left <= SOON || undefined}>
      <svg className={styles.ring} viewBox="0 0 16 16" style={style} aria-hidden="true">
        <circle cx="8" cy="8" r="6.5" />
        <circle cx="8" cy="8" r="6.5" pathLength="1" />
      </svg>
      <span id={id} role="timer">
        {t('grants.ask.timer', { time: countdownOf(left) })}
      </span>
      <span className="visually-hidden" role="status">
        {spoken !== undefined && left > 0 && t('grants.ask.left', { seconds: spoken })}
      </span>
    </span>
  );
}
