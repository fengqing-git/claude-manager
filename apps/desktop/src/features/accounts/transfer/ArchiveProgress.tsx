import { Archive } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ArchiveStage } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { StepProgress } from './StepProgress';
import type { ArchiveProgressView } from './useArchiveProgress';

/** Stages whose bytes are the person's data; the others are counted across holes and zeros. */
const DATA_STAGES: ReadonlySet<ArchiveStage> = new Set([
  'linuxCopy',
  'linuxCheck',
  'writing',
  'reading',
  'extracting',
]);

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

/** An export or import, step by step. */
export function ArchiveProgress({ kind, file, progress, room }: Props) {
  const { t } = useTranslation();
  const format = useFormat();
  const { stage, stages, done, total, remaining } = progress;
  const amount = DATA_STAGES.has(stage)
    ? t('accountTransfer.progress.bytes', {
        done: format.bytes(Math.min(done, total)),
        total: format.bytes(total),
      })
    : `${Math.floor((Math.min(done, total) / Math.max(total, 1)) * 100)}%`;
  return (
    <StepProgress
      icon={<Archive aria-hidden="true" />}
      subject={file}
      label={t(`accountTransfer.progress.${kind}Steps`)}
      steps={stages.map((step) => ({
        id: step,
        label: t(`accountTransfer.progress.stage.${step}`),
      }))}
      current={stage}
      done={done}
      total={total}
      amount={amount}
      remaining={remaining}
      room={room}
    />
  );
}
