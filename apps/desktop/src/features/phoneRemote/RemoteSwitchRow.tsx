import { useTranslation } from 'react-i18next';
import type { RemoteStatus } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { StatusDot } from '@/ui/StatusDot';
import { EngineNote } from './EngineNote';
import { type LinkFix, linkLine } from './linkStatus';
import styles from './PhoneRemoteSettings.module.css';
import { PresenceSwitchRow } from './PresenceSwitchRow';
import { usePresenceGate } from './usePresenceGate';
import type { useRemoteActions } from './useRemoteActions';

export interface RemoteSwitchRowProps {
  status: RemoteStatus;
  actions: ReturnType<typeof useRemoteActions>;
}

/**
 * 「手機遙控」 and its switch, with what the connection is doing under the label and, when it
 * is paused, the one button that gets it going again. Turning it on waits for the system to
 * verify the person; turning it off doesn't. Under it, what phones still need while the new
 * conversation engine is off.
 */
export function RemoteSwitchRow({ status, actions }: RemoteSwitchRowProps) {
  const { t } = useTranslation();
  const gate = usePresenceGate(status.isEnabled);
  // The retry countdown moves every second; nothing else on the row does.
  const now = useNow(1_000, status.link.state === 'retrying');
  const line = linkLine(status, now, t, isWindows());
  const { enable, disable, reconnect } = actions;

  const fixes: Record<LinkFix, { label: string; run: () => void }> = {
    retryNow: { label: t('settings.phone.retryNow'), run: () => reconnect.mutate() },
    reconnect: { label: t('settings.phone.reconnect'), run: () => reconnect.mutate() },
    retry: { label: t('common.retry'), run: () => reconnect.mutate() },
  };
  const fix = status.isEnabled && line.fix ? fixes[line.fix] : null;

  const change = (enabled: boolean) => {
    if (enabled) {
      void gate.run(enable);
    } else {
      gate.clear();
      disable();
    }
  };

  return (
    <>
      <PresenceSwitchRow
        label={t('settings.phone.remote')}
        description={
          !status.isEnabled ? (
            t('settings.phone.remoteNote')
          ) : line.text ? (
            <span key={status.link.state} className={styles.state} data-tone={line.tone}>
              <StatusDot tone={line.tone} size="small" />
              <span>{line.text}</span>
            </span>
          ) : undefined
        }
        isSelected={status.isEnabled}
        presence={gate.state}
        purpose="enable"
        onChange={change}
        accessory={
          fix && (
            <Button
              size="small"
              className={styles.fix}
              isPending={reconnect.isPending}
              onPress={fix.run}
            >
              {fix.label}
            </Button>
          )
        }
      />
      <EngineNote isEnabled={status.isEnabled} isTurningOn={gate.isWaiting} />
    </>
  );
}
