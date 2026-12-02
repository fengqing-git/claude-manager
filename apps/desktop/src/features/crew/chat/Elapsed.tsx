import { useTranslation } from 'react-i18next';
import { useNow } from '@/features/claudeChat/useNow';
import styles from './QueueStage.module.css';

/** A wait says how long it takes once it took this long. */
const SHOWN_AFTER_MS = 5_000;

/** How long something has waited since `since`, for the eye alone: it changes every second. */
export function Elapsed({ since }: { since: number }) {
  const { t } = useTranslation();
  const passed = useNow(true) - since;
  if (passed < SHOWN_AFTER_MS) return null;
  const seconds = Math.floor(passed / 1000);
  return (
    <span className={styles.elapsed} aria-hidden="true">
      {seconds < 60
        ? t('crew.stage.seconds', { count: seconds })
        : t('crew.stage.minutes', { minutes: Math.floor(seconds / 60), seconds: seconds % 60 })}
    </span>
  );
}
