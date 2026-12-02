import { Pause, Play } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewWorkers } from '@/ipc/crewQueries';
import type { CrewWorker } from '@/ipc/types';
import { Tooltip } from '@/ui/Tooltip';
import { pauseAllShortcut } from '../crewKeys';
import styles from './PausePill.module.css';
import { usePauseAll } from './usePauseAll';

/** A second press this soon after the capsule changed is the same click landing twice. */
const SETTLE_MS = 500;

/** Whether `value` has differed from what it was at first: what arrives after that animates. */
function useHasChanged(value: boolean): boolean {
  const [initial] = useState(value);
  const [hasChanged, setChanged] = useState(false);
  if (!hasChanged && value !== initial) setChanged(true);
  return hasChanged;
}

/** Tasks at work in every project, which pausing all work would stop. */
export function runningEverywhere(workers: readonly CrewWorker[] | undefined): number {
  return new Set((workers ?? []).flatMap((worker) => worker.running)).size;
}

/**
 * The header's capsule: how many tasks work now. Hovered or focused, the same capsule offers to
 * pause all work in every project, its two faces sharing one place so nothing moves; paused, it
 * turns amber with the way back.
 */
export function PausePill() {
  const { t } = useTranslation();
  const pause = usePauseAll();
  const { data: workers } = useCrewWorkers();
  const running = runningEverywhere(workers);
  const statusId = useId();
  const shortcut = pauseAllShortcut()?.display;
  const isPaused = pause.state?.paused === true;
  const hasChanged = useHasChanged(isPaused);
  const settled = useRef(0);
  // The keyboard follows the press to the control that takes the capsule's place.
  const control = useRef<HTMLButtonElement>(null);
  const resume = useRef<HTMLButtonElement>(null);
  const keepFocus = useRef(false);
  useEffect(() => {
    if (!keepFocus.current) return;
    keepFocus.current = false;
    (isPaused ? resume : control).current?.focus({ preventScroll: true });
  }, [isPaused]);
  const press = (act: () => void) => () => {
    if (Date.now() < settled.current) return;
    settled.current = Date.now() + SETTLE_MS;
    keepFocus.current = document.activeElement === (isPaused ? resume : control).current;
    act();
  };

  const status =
    running > 0 ? t('crew.pause.pill.running', { count: running }) : t('crew.pause.pill.idle');
  const dot = <i className={styles.dot} data-live={running > 0 || undefined} aria-hidden="true" />;

  if (!pause.state) {
    return (
      <span className={styles.control} data-static>
        <span className={styles.face}>
          {dot}
          <span className={styles.text}>{status}</span>
        </span>
      </span>
    );
  }

  if (isPaused) {
    const count = pause.state.held + pause.state.waiting;
    return (
      <div className={styles.paused} data-arrived={hasChanged || undefined}>
        <Pause className={styles.pausedIcon} aria-hidden="true" />
        <span className={styles.pausedText}>
          {count > 0 ? t('crew.pause.pill.pausedCount', { count }) : t('crew.pause.pill.paused')}
        </span>
        <Tooltip content={t('crew.pause.pill.resume')} shortcut={shortcut}>
          <Button ref={resume} className={styles.resume} onPress={press(pause.resume)}>
            <Play className={styles.resumeIcon} aria-hidden="true" />
            <span className={styles.resumeLabel}>{t('crew.pause.pill.resume')}</span>
          </Button>
        </Tooltip>
      </div>
    );
  }

  return (
    <Tooltip content={t('crew.pause.pill.actionTip')} shortcut={shortcut}>
      <Button
        ref={control}
        className={styles.control}
        data-arrived={hasChanged || undefined}
        aria-label={t('crew.pause.pill.actionLabel', { count: running })}
        aria-describedby={statusId}
        onPress={press(pause.pause)}
      >
        <span id={statusId} className={styles.face} data-face="status">
          {dot}
          <span className={styles.text}>{status}</span>
          {running > 0 && (
            <span className={styles.short} aria-hidden="true">
              {running}
            </span>
          )}
        </span>
        <span className={styles.face} data-face="action" aria-hidden="true">
          <Pause className={styles.actionIcon} />
          <span className={styles.text}>{t('crew.pause.pill.action')}</span>
          {running > 0 && <span className={styles.count}>{running}</span>}
        </span>
      </Button>
    </Tooltip>
  );
}
