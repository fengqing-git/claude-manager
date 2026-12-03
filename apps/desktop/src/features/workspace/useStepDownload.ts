import { useState } from 'react';
import { isIdle, type TrafficReading } from '@/ipc/traffic';
import type { SetupProgress, SetupState, SetupStep } from '@/ipc/types';

/** Steps that can download: apt when the bundled packages can't be used, Claude Code, Chrome. */
const DOWNLOADING_STEPS: ReadonlySet<SetupStep> = new Set(['packages', 'claudeCode', 'browser']);

export interface StepDownload {
  step: SetupStep;
  progress?: SetupProgress;
  /** Bytes a second coming in now, or `null` when unknown. */
  speed: number | null;
  /** False once the network went quiet while the step still runs; the last reading stays. */
  isActive: boolean;
}

/**
 * The running step's download while it downloads: the account's traffic gives the speed (it
 * updates every second, the step's progress averages five), the progress gives the rest. Once
 * shown it stays until the step ends, so the panel doesn't jump when the network pauses.
 */
export function useStepDownload(
  setup: SetupState | undefined,
  traffic: TrafficReading | null,
): StepDownload | null {
  const [last, setLast] = useState<StepDownload | null>(null);
  const step = setup?.kind === 'running' ? setup.step : null;
  const progress = setup?.kind === 'running' ? setup.progress : undefined;
  const isBusy = traffic !== null && !isIdle(traffic);

  if (step && DOWNLOADING_STEPS.has(step) && (progress || isBusy)) {
    const speed = traffic ? traffic.sample.down : (progress?.bytesPerSecond ?? null);
    if (last?.step !== step || last.progress !== progress) {
      setLast({ step, progress, speed, isActive: true });
    }
    return { step, progress, speed, isActive: true };
  }
  if (last && last.step !== step) setLast(null);
  return last?.step === step ? { ...last, speed: null, isActive: false } : null;
}
