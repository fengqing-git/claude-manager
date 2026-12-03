import { SquareTerminal } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { usesGuestBrowser } from '@/features/accounts/browser/guestBrowser';
import { isProxyHidden } from '@/features/accounts/hiddenProxy';
import { useProxy, useTraffic } from '@/ipc/queries';
import type { InstanceView, SetupState, SetupStep } from '@/ipc/types';
import { Button } from '@/ui/Button';
import styles from './SetupChecklist.module.css';
import { SetupDownload } from './SetupDownload';
import { StartupPanel, type StartupStep, stepStatus } from './StartupPanel';
import { useStepDownload } from './useStepDownload';

const SETUP_STEPS: readonly SetupStep[] = ['system', 'packages', 'claudeCode'];
/** With the browser inside Linux, it gets Google Chrome as well. */
const GUEST_SETUP_STEPS: readonly SetupStep[] = [...SETUP_STEPS, 'browser'];

/** The steps the account's setup goes through; one Linux reports is always among them. */
export function setupSteps(isGuest: boolean, setup?: SetupState): readonly SetupStep[] {
  const isInstallingBrowser = setup?.kind === 'running' && setup.step === 'browser';
  return isGuest || isInstallingBrowser ? GUEST_SETUP_STEPS : SETUP_STEPS;
}

/** The step setup is on; a failed attempt starts over from the first one when it retries. */
export function setupStepIndex(
  setup: SetupState | undefined,
  steps: readonly SetupStep[] = SETUP_STEPS,
): number {
  if (setup?.kind === 'running') return steps.indexOf(setup.step);
  return setup?.kind === 'done' ? steps.length : 0;
}

interface SetupChecklistProps {
  view: InstanceView;
  /** Opens a shell tab, which works while setup runs. */
  onOpenShell?: () => void;
}

/** Claude Code being installed inside Linux the first time, while a Claude tab waits. */
export function SetupChecklist({ view, onOpenShell }: SetupChecklistProps) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const proxy = useProxy(view.instance.proxyId);
  const traffic = useTraffic(view.instance.id);
  const { setup, proxyHealth } = view.status;
  const order = setupSteps(usesGuestBrowser(), setup);
  const current = setupStepIndex(setup, order);
  const download = useStepDownload(setup, traffic);
  const attempt = download?.progress?.attempt ?? 1;
  const steps: StartupStep[] = [
    { id: 'linux', label: t('setup.linuxStarted'), status: 'done' },
    ...order.map((step, index): StartupStep => {
      const label = t(`setup.step.${step}`);
      const isDownloading = download?.step === step;
      return {
        id: step,
        label,
        status: stepStatus(index, current),
        detail:
          isDownloading && attempt >= 2 ? t('setup.progress.attempt', { attempt }) : undefined,
        extra: isDownloading ? <SetupDownload label={label} download={download} /> : undefined,
      };
    }),
  ];
  const isRefused = proxyHealth === 'authFailed';
  // A version that doesn't exist won't install on a retry; another one has to be chosen.
  const missingVersion =
    setup?.kind === 'failed' && setup.error.code === 'claude_version_unavailable'
      ? (setup.error.params?.version ?? '')
      : null;
  // A switch that failed leaves the version installed before; it is tried again.
  const switchVersion =
    setup?.kind === 'failed' && setup.error.code === 'claude_version_switch_failed'
      ? (setup.error.params?.version ?? '')
      : null;
  const versionToChoose = missingVersion ?? switchVersion;
  // Only the company can fix its own proxy's sign-in; there is no editor to offer.
  const isHidden = isProxyHidden(view);
  const note =
    missingVersion !== null
      ? t('setup.versionUnavailable', { version: missingVersion })
      : switchVersion !== null
        ? t('setup.switchFailed', { version: switchVersion })
        : setup?.kind === 'failed'
          ? t('setup.retrying')
          : isRefused
            ? t(isHidden ? 'managedProxy.setupAuthFailed' : 'setup.proxyAuthFailed')
            : proxyHealth === 'degraded'
              ? t('setup.proxyDegraded')
              : proxyHealth === 'down'
                ? t('setup.proxyDown')
                : null;
  const isDanger = isRefused || missingVersion !== null;

  return (
    <StartupPanel
      title={t('setup.title', { name: view.instance.name })}
      meta={t('setup.duration')}
      steps={steps}
      stepsLabel={t('setup.steps')}
    >
      {note && (
        <div className={styles.note} data-tone={isDanger ? 'danger' : 'warn'}>
          <span className={styles.noteText}>{note}</span>
          {versionToChoose !== null && (
            <Button
              size="small"
              onPress={() =>
                dialogs.open({
                  kind: 'accountSettings',
                  instanceId: view.instance.id,
                  section: 'linux',
                })
              }
            >
              {t('errorAction.chooseClaudeVersion')}
            </Button>
          )}
          {isRefused && proxy && !isHidden && (
            <Button
              size="small"
              onPress={() => dialogs.open({ kind: 'proxyEditor', proxyId: proxy.id })}
            >
              {t('errorAction.editProxy')}
            </Button>
          )}
        </div>
      )}
      {onOpenShell && (
        <div className={styles.shell}>
          <Button size="small" icon={<SquareTerminal />} onPress={onOpenShell}>
            {t('setup.openShell')}
          </Button>
        </div>
      )}
    </StartupPanel>
  );
}
