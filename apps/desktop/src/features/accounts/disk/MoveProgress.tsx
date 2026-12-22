import { HardDrive } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { StepProgress } from '@/features/accounts/transfer/StepProgress';
import { useDiskMove } from '@/ipc/queries';
import type { DiskMoveStage, InstanceId } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';

type Step = Exclude<DiskMoveStage, 'waiting' | 'preparing'>;

/** What people see of a move; waiting and preparing belong to the first step that follows. */
const STEPS: readonly Step[] = ['copying', 'verifying', 'switching', 'confirming', 'removingOld'];

/** The steps that read or write the whole sandbox. */
const MEASURED: ReadonlySet<Step> = new Set<Step>(['copying', 'verifying']);

const isStep = (stage: DiskMoveStage): stage is Step =>
  stage !== 'waiting' && stage !== 'preparing';

interface Props {
  instance: InstanceId;
  /** Where it goes, in words: `搬到 /Volumes/T7/Claude Manager Linux`. */
  subject: string;
  /** From the account's state; undefined between the press and the daemon's first word. */
  stage: DiskMoveStage | undefined;
  stages: readonly DiskMoveStage[] | undefined;
}

/** A sandbox's move, step by step, like an export. */
export function MoveProgress({ instance, subject, stage = 'preparing', stages }: Props) {
  const { t } = useTranslation();
  const format = useFormat();
  const reading = useDiskMove(instance);
  // The state and the reports travel apart: a report of the stage before says nothing any more.
  const current = reading?.stage === stage ? reading : undefined;
  const steps = stages ? stages.filter(isStep) : STEPS;
  const done = current?.done ?? 0;
  const total = isStep(stage) ? (current?.total ?? 0) : 0;
  return (
    <StepProgress
      icon={<HardDrive aria-hidden="true" />}
      subject={subject}
      label={t('disks.move.steps')}
      steps={steps.map((step) => ({
        id: step,
        label: t(`disks.move.stage.${step}`),
        isUnmeasured: !MEASURED.has(step),
      }))}
      current={isStep(stage) ? stage : (steps[0] ?? 'copying')}
      done={done}
      total={total}
      amount={t('disks.move.bytes', {
        done: format.bytes(Math.min(done, total)),
        total: format.bytes(total),
      })}
      remaining={current?.remaining ?? null}
      caption={
        stage === 'waiting'
          ? t('disks.move.waiting')
          : stage === 'preparing'
            ? t('disks.move.preparing')
            : undefined
      }
      room={STEPS.length}
    />
  );
}
