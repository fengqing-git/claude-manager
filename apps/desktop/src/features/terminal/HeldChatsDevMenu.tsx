import { useQueryClient } from '@tanstack/react-query';
import { FlaskConical } from 'lucide-react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDaemon } from '@/ipc/DaemonProvider';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem, MenuSection, MenuSeparator } from '@/ui/Menu';
import {
  canSimulateRelaunch,
  type RelaunchKind,
  simulateRecovery,
  simulateRelaunch,
  simulateViewers,
} from './devRelaunch';

/**
 * Development only, against the mock background service: quits and reopens the app around the
 * chats it holds, with what may happen to them meanwhile, and plays other windows, lag, and
 * the daemon rebuilding a conversation.
 */
export function HeldChatsDevMenu() {
  const { t } = useTranslation();
  const client = useDaemon();
  const queryClient = useQueryClient();
  if (!canSimulateRelaunch()) return null;
  const relaunches: { kind: RelaunchKind; label: string }[] = [
    { kind: 'plain', label: t('dev.relaunchApp') },
    { kind: 'serviceRestarted', label: t('dev.relaunchAfterServiceRestart') },
    { kind: 'accountStopped', label: t('dev.relaunchAfterAccountStop') },
    { kind: 'idle', label: t('dev.relaunchAfterIdle') },
    { kind: 'otherVersion', label: t('dev.relaunchOtherVersion') },
  ];
  return (
    <MenuTrigger>
      <IconButton label={t('dev.chatHosts')} icon={<FlaskConical />} size="small" />
      <Menu aria-label={t('dev.chatHosts')}>
        <MenuSection>
          {relaunches.map((item) => (
            <MenuItem
              key={item.kind}
              id={item.kind}
              onAction={() => void simulateRelaunch(item.kind, client, queryClient)}
            >
              {item.label}
            </MenuItem>
          ))}
        </MenuSection>
        <MenuSeparator />
        <MenuSection>
          <MenuItem id="takenOver" onAction={() => simulateViewers('takenOver')}>
            {t('dev.chatTakenOver')}
          </MenuItem>
          <MenuItem id="lagged" onAction={() => simulateViewers('lagged')}>
            {t('dev.chatLagged')}
          </MenuItem>
        </MenuSection>
        <MenuSeparator />
        <MenuSection>
          <MenuItem id="rebuilding" onAction={() => simulateRecovery('rebuilding')}>
            {t('dev.chatRebuilding')}
          </MenuItem>
          <MenuItem id="rebuildStopped" onAction={() => simulateRecovery('stopped')}>
            {t('dev.chatRebuildStopped')}
          </MenuItem>
        </MenuSection>
      </Menu>
    </MenuTrigger>
  );
}
