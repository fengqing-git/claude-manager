import type { TFunction } from 'i18next';
import { ProgressBar } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { type Format, useFormat } from '@/lib/useFormat';
import styles from './SetupDownload.module.css';
import type { StepDownload } from './useStepDownload';

export interface DownloadFigures {
  /** How much is in, from 0 to 1, when the download's size is known. */
  fraction: number | null;
  /** 「42.1 MB／102 MB」, or 「已下載 9 MB」 while the size is unknown. */
  amount: string | null;
  /** The speed, or the countdown to the next try after a stall. */
  status: string | null;
  isStalled: boolean;
}

/** What the download row says; the speed goes once the file is complete or the network rests. */
export function downloadFigures(
  { progress, speed, isActive }: StepDownload,
  format: Pick<Format, 'bytes' | 'rate'>,
  t: TFunction,
): DownloadFigures {
  const done = progress?.done;
  const total = progress?.total;
  const hasSize = done !== undefined && total !== undefined && total > 0;
  const isComplete = hasSize && done >= total;
  let amount: string | null = null;
  if (hasSize) {
    amount = t('setup.progress.amount', {
      done: format.bytes(Math.min(done, total)),
      total: format.bytes(total),
    });
  } else if (progress && progress.bytes > 0) {
    amount = t('setup.progress.downloaded', { size: format.bytes(progress.bytes) });
  }
  const isStalled = progress?.retryInSeconds !== undefined;
  let status: string | null = null;
  if (progress?.retryInSeconds !== undefined) {
    status = t('setup.progress.stalled', { seconds: progress.retryInSeconds });
  } else if (isActive && !isComplete && speed !== null) {
    status = format.rate(speed);
  }
  return {
    fraction: hasSize ? Math.min(1, Math.max(0, done / total)) : null,
    amount,
    status,
    isStalled,
  };
}

interface SetupDownloadProps {
  /** The step's name, which the bar is announced by. */
  label: string;
  download: StepDownload;
}

/**
 * A setup step's download under its label: how much on the left, how fast (or the stall's
 * countdown) on the right, and the bar, determinate once the size is known. Not a live region:
 * the numbers tick every second and are read when reached, never announced.
 */
export function SetupDownload({ label, download }: SetupDownloadProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const { fraction, amount, status, isStalled } = downloadFigures(download, format, t);
  const attempt = download.progress?.attempt ?? 1;
  const total = download.progress?.total;

  return (
    <div
      className={styles.download}
      data-stalled={isStalled || undefined}
      data-resting={!download.isActive || undefined}
    >
      <div className={styles.figures}>
        <span className={styles.amount}>{amount}</span>
        {status && <span className={styles.status}>{status}</span>}
        {attempt >= 2 && (
          <span className="visually-hidden">{t('setup.progress.attempt', { attempt })}</span>
        )}
      </div>
      <ProgressBar
        aria-label={label}
        value={fraction === null ? undefined : (download.progress?.done ?? 0)}
        maxValue={fraction === null ? undefined : total}
        isIndeterminate={fraction === null}
      >
        {({ percentage, isIndeterminate }) => (
          <div className={styles.track}>
            <div
              className={styles.fill}
              data-indeterminate={isIndeterminate || undefined}
              style={isIndeterminate ? undefined : { width: `${percentage ?? 0}%` }}
            />
          </div>
        )}
      </ProgressBar>
    </div>
  );
}
