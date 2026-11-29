import { useTranslation } from 'react-i18next';
import { MAX_STEER_BYTES } from './steerImages';
import { hintKey, type SteerMode } from './steerMode';
import styles from './TaskComposer.module.css';

/** The counter shows once a message comes this close to the limit. */
const NEAR_LIMIT = 0.8;

function kilobytes(bytes: number): string {
  return (bytes / 1024).toFixed(1);
}

/**
 * The line under the task's box: how the message will reach the helper, or why it can't. A
 * message near the limit counts up; past it the line says so instead.
 */
export function SteerHint({
  id,
  mode,
  helper,
  bytes,
  isHidden,
}: {
  id: string;
  mode: SteerMode;
  helper: string;
  bytes: number;
  /** The box itself says it already, as its placeholder; screen readers still hear it here. */
  isHidden: boolean;
}) {
  const { t } = useTranslation();
  const isTooLong = bytes > MAX_STEER_BYTES;
  const limit = String(MAX_STEER_BYTES / 1024);
  const key = hintKey(mode);
  const text = isTooLong
    ? t('teamSteer.tooLong', { size: kilobytes(bytes), limit })
    : key === null
      ? ''
      : t(`teamSteer.hint.${key}`, { helper });
  return (
    <p
      id={id}
      className={isHidden ? 'visually-hidden' : styles.hint}
      data-tone={isTooLong ? 'danger' : undefined}
    >
      {!isTooLong && (mode.kind === 'live' || mode.kind === 'queued') && (
        <span className={styles.dot} data-kind={mode.kind} aria-hidden="true" />
      )}
      <span className={styles.hintText}>{text}</span>
      {!isTooLong && bytes > MAX_STEER_BYTES * NEAR_LIMIT && (
        <span className={styles.counter}>
          {t('teamSteer.counter', { size: kilobytes(bytes), limit })}
        </span>
      )}
    </p>
  );
}
