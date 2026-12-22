import { Lock, Unplug } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AccountMenuItems } from '@/features/accounts/AccountMenuItems';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { CrewSeatsMark } from '@/features/accounts/crewSeats/CrewSeatsBadge';
import { useCrewSeats } from '@/features/accounts/crewSeats/useCrewSeats';
import { MonitoredMark, monitoredScope } from '@/features/accounts/MonitoredBadge';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import { useAccountStatus } from '@/features/accounts/useAccountStatus';
import type { InstanceView } from '@/ipc/types';
import { ContextMenu, useContextMenu } from '@/ui/ContextMenu';
import { SidebarItem } from '@/ui/SidebarItem';
import { StatusDot } from '@/ui/StatusDot';
import styles from './Sidebar.module.css';

export function SidebarAccountItem({
  view,
  isCurrent,
}: {
  view: InstanceView;
  isCurrent: boolean;
}) {
  const { t } = useTranslation();
  const status = useAccountStatus(view);
  const seats = useCrewSeats(view.instance.id);
  const actions = useAccountActions(view);
  const { triggerProps, state } = useContextMenu();
  const { name } = view.instance;
  // Where the status dot would be, a copy the company keeps stopped here has a quiet lock, and an
  // account whose disk is missing a pulled plug; the row's name and the mark's tooltip say why.
  const dot = status.isCopyBlocked ? (
    <span className={styles.lock} title={actions.cantStart}>
      <Lock aria-hidden="true" />
    </span>
  ) : status.diskMissing ? (
    <span className={styles.unplugged} title={actions.cantStart}>
      <Unplug aria-hidden="true" />
    </span>
  ) : status.tone === 'off' ? undefined : (
    <StatusDot tone={status.tone} className={styles.statusDot} />
  );
  const monitored = monitoredScope(view.status);
  const trailing =
    seats.text || monitored ? (
      <>
        {monitored && <MonitoredMark />}
        {seats.text && <CrewSeatsMark title={seats.text} />}
        {dot}
      </>
    ) : (
      dot
    );
  const label = [
    status.accessibleName,
    ...(seats.text ? [seats.text] : []),
    ...(monitored === 'account' ? [t('monitoring.title')] : []),
    ...(monitored === 'desktop' ? [t('monitoring.desktopOnly.title')] : []),
  ].join(t('common.listSeparator'));
  return (
    <>
      <SidebarItem
        {...triggerProps}
        href={`/accounts/${view.instance.slot}`}
        icon={<AccountAvatar instance={view.instance} />}
        label={name}
        trailing={trailing}
        aria-label={label}
        isCurrent={isCurrent}
      />
      <ContextMenu state={state} aria-label={name}>
        <AccountMenuItems view={view} actions={actions} />
      </ContextMenu>
    </>
  );
}
