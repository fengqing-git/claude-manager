import { CircleAlert, CircleCheck, CircleHelp, RefreshCw, TriangleAlert } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { RestartDaemonButton } from '@/features/settings/RestartDaemonButton';
import { useHost } from '@/ipc/DaemonProvider';
import { useStopHost } from '@/ipc/mutations';
import { useHostStatus } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { KeyHint } from '@/ui/KeyHint';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import styles from './HostControlGroup.module.css';
import { checkFailure, permissionState, type PermissionState as State } from './hostCheck';

type Permission = 'screenRecording' | 'accessibility';

export interface HostControlGroupProps {
  accounts: readonly InstanceView[];
}

/**
 * Claude Manager's own `host` server, which every account has: the macOS permissions it needs,
 * and a way to stop all control at once while it happens.
 */
export function HostControlGroup({ accounts }: HostControlGroupProps) {
  const { t } = useTranslation();
  const windows = isWindows();
  const host = useHost();
  const showError = useErrorToast();
  const { data: status, error: statusError, refetch } = useHostStatus(true);
  // Only the person's own recheck spins; the polling in the background stays quiet.
  const [isRechecking, setRechecking] = useState(false);
  const stop = useStopHost({ onError: (error) => showError(error) });
  const names = (views: readonly InstanceView[]) =>
    views.map((view) => view.instance.name).join(t('mcp.host.separator'));
  const active = accounts.filter((view) => status?.active.includes(view.instance.id));
  const failure = checkFailure(status, statusError != null);
  const states = {
    screenRecording: permissionState(status?.screenRecording, failure),
    accessibility: permissionState(status?.accessibility, failure),
  };
  // Said once for both rows, which share the one check.
  const shownFailure = Object.values(states).includes('failed') ? failure : null;

  const recheck = () => {
    setRechecking(true);
    void refetch().finally(() => setRechecking(false));
  };

  const permissionRow = (permission: Permission) => (
    <SettingsRow
      key={permission}
      label={t(`mcp.host.permission.${permission}`)}
      description={<PermissionState state={states[permission]} />}
    >
      {states[permission] === 'notAllowed' && (
        <Button size="small" onPress={() => void host.openSystemSettings(permission)}>
          {t('mcp.host.openSettings')}
        </Button>
      )}
    </SettingsRow>
  );

  // Windows needs no permissions, so there the group only appears while control happens.
  if (windows && active.length === 0) return null;

  return (
    <SettingsGroup title={t('mcp.host.title')} className={windows ? styles.appearing : undefined}>
      {!windows && permissionRow('screenRecording')}
      {!windows && permissionRow('accessibility')}
      {!windows && shownFailure && (
        <SettingsRow>
          <InlineError
            tone="warn"
            title={t(`mcp.host.checkProblem.${shownFailure}.title`)}
            hint={t(`mcp.host.checkProblem.${shownFailure}.hint`)}
            actions={
              shownFailure === 'sessionLost' ? (
                // Nothing the old service starts can reach this login's screen; only a new one can.
                <RestartDaemonButton
                  label={(willAsk) =>
                    t(willAsk ? 'mcp.host.restartServiceAsk' : 'mcp.host.restartService')
                  }
                />
              ) : (
                <Button
                  size="small"
                  icon={<RefreshCw />}
                  isPending={isRechecking}
                  onPress={recheck}
                >
                  {t('mcp.recheck')}
                </Button>
              )
            }
          />
        </SettingsRow>
      )}
      {active.length > 0 && (
        <SettingsRow
          className={windows ? undefined : styles.appearing}
          label={
            <span className={styles.live}>
              <span className={styles.pulse} aria-hidden="true" />
              {t('mcp.host.active', { accounts: names(active) })}
            </span>
          }
          description={
            <span className={styles.shortcut}>
              {t('mcp.host.shortcut')}
              <KeyHint keys={windows ? '⌃⌥⇧.' : '⌃⌥⌘.'} />
            </span>
          }
        >
          <Button
            size="small"
            variant="destructive"
            isPending={stop.isPending}
            onPress={() => stop.mutate(null)}
          >
            {t('mcp.host.stopAll')}
          </Button>
        </SettingsRow>
      )}
    </SettingsGroup>
  );
}

function PermissionState({ state }: { state: State }) {
  const { t } = useTranslation();
  const shown: Record<State, [string, ReactNode, string]> = {
    allowed: ['ok', <CircleCheck key="ok" />, t('mcp.host.allowed')],
    notAllowed: ['warn', <TriangleAlert key="warn" />, t('mcp.host.notAllowed')],
    failed: ['failed', <CircleAlert key="failed" />, t('mcp.host.cannotCheck')],
    checking: ['unknown', <CircleHelp key="unknown" />, t('mcp.host.checking')],
  };
  const [tone, icon, text] = shown[state];
  return (
    <span className={styles.state} data-tone={tone}>
      <span className={styles.icon} aria-hidden="true">
        {icon}
      </span>
      {text}
    </span>
  );
}
