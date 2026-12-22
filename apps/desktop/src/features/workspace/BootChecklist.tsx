import { type ReactNode, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { awaitsTimezone } from '@/features/accounts/proxyRegion';
import { useBootProgress, useProxy } from '@/ipc/queries';
import type { BootPhase, InstanceView } from '@/ipc/types';
import { ProgressBar } from '@/ui/ProgressBar';
import styles from './BootChecklist.module.css';
import { StartupPanel, type StartupStep, stepStatus } from './StartupPanel';

/** The phases this boot will go through, in the daemon's order, as far as the app can tell. */
export function bootSteps(seen: ReadonlySet<BootPhase>): BootPhase[] {
  const steps: BootPhase[] = ['checkingProxy'];
  if (seen.has('waitingForDownload')) {
    // Only an account that waits for its time zone asks its proxy before Linux is downloaded.
    const [first] = seen;
    if (first === 'checkingProxy') steps.push('waitingForDownload');
    else steps.unshift('waitingForDownload');
  }
  steps.push('preparingDisk', 'startingLinux');
  // The firmware tidies its settings only now and then, so the step appears when it starts.
  if (seen.has('tidyingFirmware')) steps.push('tidyingFirmware');
  steps.push('waitingForLinux');
  // Linux sets itself up on an account's first boot only, so the step appears when it starts.
  if (seen.has('firstTimeSetup')) steps.push('firstTimeSetup');
  steps.push('connectingFolders');
  steps.push('ready');
  return steps;
}

/** An account starting up, step by step, with the real phases from the daemon. */
export function BootChecklist({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const { state } = view.status;
  const phase = state.kind === 'starting' ? state.phase : null;
  const progress = useBootProgress(view.instance.id);
  const proxy = useProxy(view.instance.proxyId);
  const [seen, setSeen] = useState<ReadonlySet<BootPhase>>(() => new Set(phase ? [phase] : []));

  useEffect(() => {
    if (phase) setSeen((current) => (current.has(phase) ? current : new Set([...current, phase])));
  }, [phase]);

  const phases = bootSteps(seen);
  const currentIndex = phase ? phases.indexOf(phase) : phases.length;
  const percent = progress && progress.phase === phase ? progress.percent : null;
  const extraOf = (step: BootPhase, label: string): ReactNode => {
    if (step === 'checkingProxy' && awaitsTimezone(view.instance)) {
      return <p className={styles.why}>{t('boot.locatingProxy')}</p>;
    }
    if (percent === null || (step !== 'waitingForDownload' && step !== 'firstTimeSetup')) {
      return undefined;
    }
    return <ProgressBar value={percent} aria-label={label} detail={`${percent}%`} />;
  };
  const steps = phases.map((step, index): StartupStep => {
    const label = t(`phase.${step}`);
    return {
      id: step,
      label,
      // After a download the proxy is checked once more, which undoes nothing.
      status: step !== phase && seen.has(step) ? 'done' : stepStatus(index, currentIndex),
      detail: step === 'checkingProxy' ? proxy?.name : undefined,
      extra: extraOf(step, label),
    };
  });

  return (
    <StartupPanel
      title={t('boot.title', { name: view.instance.name })}
      meta={seen.has('firstTimeSetup') ? t('boot.firstBoot') : undefined}
      steps={steps}
      stepsLabel={t('boot.steps')}
    />
  );
}
