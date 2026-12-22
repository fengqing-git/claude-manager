import { useEffect, useState } from 'react';
import { ProgressBar } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { requestTerminalFocus } from '@/features/terminal/terminalFocus';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { Button } from '@/ui/Button';
import { Spinner } from '@/ui/Spinner';
import styles from './BulkStrip.module.css';
import type { OpenRun } from './openRun';

/** Looking where they are open is over before this as a rule, and then says nothing. */
const SAYS_AFTER_MS = 600;

export interface BulkStripProps {
  run: OpenRun | null;
  onStop(): void;
}

/** Under the card, while a folder's conversations open: how far it got, and a way to stop it. */
export function BulkStrip({ run, onStop }: BulkStripProps) {
  const { t } = useTranslation();
  const isChecking = run?.phase === 'checking';
  const [isLong, setLong] = useState(false);
  useEffect(() => {
    if (!isChecking) return;
    const timer = window.setTimeout(() => setLong(true), SAYS_AFTER_MS);
    return () => {
      window.clearTimeout(timer);
      setLong(false);
    };
  }, [isChecking]);
  if (!run || (isChecking && !isLong)) return null;
  const { name, slot, done, total } = run;
  const label = t(`sidebar.bulk.progress.${run.phase}`, { name });
  const stop = () => {
    onStop();
    // The button goes away: the keyboard goes back to the conversation on screen.
    const active = useTerminalStore.getState().active[slot];
    if (active) requestTerminalFocus(active);
  };
  return (
    <div className={styles.strip}>
      {!isChecking && (
        <ProgressBar
          aria-label={label}
          value={done}
          maxValue={total}
          valueLabel={`${done}/${total}`}
          className={styles.track}
        >
          {({ percentage }) => (
            <span className={styles.fill} style={{ width: `${percentage ?? 0}%` }} />
          )}
        </ProgressBar>
      )}
      <span className={styles.icon} aria-hidden="true">
        <Spinner size="small" />
      </span>
      <p className={styles.label}>
        <span role="status" className={styles.name}>
          {label}
        </span>
        {!isChecking && (
          <span className={styles.count} aria-hidden="true">
            {done}/{total}
          </span>
        )}
      </p>
      <Button size="small" onPress={stop}>
        {t('sidebar.bulk.progress.stop')}
      </Button>
    </div>
  );
}
