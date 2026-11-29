import { Archive, Check } from 'lucide-react';
import { type CSSProperties, useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import type { ArchiveStage } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { announce } from '@/ui/LiveRegion';
import { ProgressBar } from '@/ui/ProgressBar';
import { Spinner } from '@/ui/Spinner';
import styles from './ArchiveProgress.module.css';
import type { ArchiveProgressView } from './useArchiveProgress';

/** Stages whose bytes are the person's data; the others are counted across holes and zeros. */
const DATA_STAGES: ReadonlySet<ArchiveStage> = new Set([
  'linuxCopy',
  'linuxCheck',
  'writing',
  'reading',
  'extracting',
]);

const STATUS = {
  done: 'boot.stepDone',
  current: 'boot.stepCurrent',
  pending: 'boot.stepPending',
} as const;

interface Props {
  kind: 'export' | 'import';
  /** The file being written or read. */
  file: string;
  progress: ArchiveProgressView;
  /**
   * The most steps this operation can list. Their room is kept from the start, so steps the
   * daemon names later never push the sheet's buttons down.
   */
  room?: number;
}

/**
 * An export or import step by step: what is done, the step that runs with its bytes and,
 * once its pace has settled, the time it still needs, and what follows. The list never
 * changes height while it runs (the step that runs always has the bar's room, measured or
 * not), so the button below it stays where the pointer is.
 */
export function ArchiveProgress({ kind, file, progress, room = 0 }: Props) {
  const { t } = useTranslation();
  const format = useFormat();
  const { stage, stages, done, total, remaining } = progress;
  const current = Math.max(0, stages.indexOf(stage));
  const label = (step: ArchiveStage) =>
    t(
      kind === 'import' && step === 'browser'
        ? 'accountTransfer.progress.importBrowser'
        : `accountTransfer.progress.stage.${step}`,
    );
  const stageLabel = label(stage);
  useEffect(() => announce(stageLabel), [stageLabel]);
  const measured = total > 0;
  const amount = DATA_STAGES.has(stage)
    ? t('accountTransfer.progress.bytes', {
        done: format.bytes(Math.min(done, total)),
        total: format.bytes(total),
      })
    : `${Math.floor((Math.min(done, total) / Math.max(total, 1)) * 100)}%`;
  return (
    <div className={styles.progress}>
      <p className={styles.file}>
        <Archive aria-hidden="true" className={styles.fileIcon} />
        <span className={styles.fileName}>{file}</span>
      </p>
      <ol
        className={styles.steps}
        aria-label={t(`accountTransfer.progress.${kind}Steps`)}
        style={{ '--room': Math.max(room, stages.length) } as CSSProperties}
      >
        {stages.map((step, index) => {
          const status = index < current ? 'done' : index === current ? 'current' : 'pending';
          const text = label(step);
          return (
            <li
              key={step}
              className={styles.step}
              data-status={status}
              aria-label={t(STATUS[status], { step: text })}
            >
              <span className={styles.marker} aria-hidden="true">
                {status === 'done' ? (
                  <Check />
                ) : status === 'current' ? (
                  measured ? (
                    <span className={styles.dot} />
                  ) : (
                    <Spinner size="small" />
                  )
                ) : (
                  <span className={styles.pending} />
                )}
              </span>
              <span className={styles.label} aria-hidden="true">
                {text}
              </span>
              {status === 'current' && !measured && (
                <div className={styles.measure} data-idle aria-hidden="true" />
              )}
              {status === 'current' && measured && (
                <div className={styles.measure}>
                  <ProgressBar
                    aria-label={text}
                    valueLabel={amount}
                    value={Math.min(done, total)}
                    maxValue={total}
                  />
                  <p className={styles.meta}>
                    <span>{amount}</span>
                    {remaining !== null && (
                      <span className={styles.remaining}>{format.eta(remaining)}</span>
                    )}
                  </p>
                </div>
              )}
            </li>
          );
        })}
      </ol>
    </div>
  );
}
