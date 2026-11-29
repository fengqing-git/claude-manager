import { CircleAlert, CircleUser, Ellipsis, Globe, LogIn, Play, Square } from 'lucide-react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { dismissDesktopSeatNotice, useUiPreferences } from '@/app/uiPreferences';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { TeamRolesBadge } from '@/features/accounts/teamRoles/TeamRolesBadge';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { InstanceView } from '@/ipc/types';
import type { ListMotionRowProps } from '@/lib/motion/useListMotion';
import { Button } from '@/ui/Button';
import { ContextMenu, useContextMenu } from '@/ui/ContextMenu';
import { IconButton } from '@/ui/IconButton';
import { ListRow, ListRowLink } from '@/ui/List';
import { Menu } from '@/ui/Menu';
import { StatusDot } from '@/ui/StatusDot';
import { AccountMenuItems } from './AccountMenuItems';
import { AccountProxyLine } from './AccountProxyLine';
import styles from './AccountRow.module.css';
import { commandOf, isActive, networkCutBy } from './accountStatus';
import { AccountBrowserNotice, AccountBrowserStatus } from './browser/AccountBrowserStatus';
import { browserHasNotice } from './browser/browserText';
import { AccountDesktopSeatNotice } from './desktop/AccountDesktopSeatNotice';
import { AccountDesktopNotice, AccountDesktopStatus } from './desktop/AccountDesktopStatus';
import { AccountDesktopTip } from './desktop/AccountDesktopTip';
import { DesktopAppIcon } from './desktop/desktopIcon';
import {
  desktopHasNotice,
  desktopIsDisabled,
  desktopNeedsSeatSignIn,
  desktopShowsListTip,
} from './desktop/desktopText';
import { MonitoredBadge } from './MonitoredBadge';
import { TrafficReadout } from './TrafficReadout';
import { useAccountActions } from './useAccountActions';
import { useAccountStatus } from './useAccountStatus';

/** One account in the overview: who it is, what it is doing, and how it reaches out. */
export function AccountRow({
  view,
  motion,
}: {
  view: InstanceView;
  /** From the overview's `useListMotion`: arriving, leaving and moving with the others. */
  motion?: ListMotionRowProps;
}) {
  const { t } = useTranslation();
  const status = useAccountStatus(view);
  const actions = useAccountActions(view);
  const { triggerProps, state: menuState } = useContextMenu();
  const { instance } = view;
  const { state, pendingRestart, signedInAs, signInEnded } = view.status;
  const active = isActive(state);
  const busy = state.kind === 'stopping' || state.kind === 'deleting';
  const networkCut = networkCutBy(view.status);
  const menuLabel = t('nav.accountRowMenu', { name: instance.name });
  const { desktopListTipDismissed, desktopSeatNoticeDismissed } = useUiPreferences();
  const showsDesktopTip = desktopShowsListTip(actions.desktop.status, desktopListTipDismissed);
  const showsSeatNotice = desktopNeedsSeatSignIn(
    view,
    actions.desktop.status,
    desktopSeatNoticeDismissed[instance.id] === true,
  );

  return (
    <ListRow className={styles.row} data-state={state.kind} {...triggerProps} {...motion}>
      <AccountAvatar instance={instance} size="large" className={styles.avatar} />
      <div className={styles.identity}>
        <p className={styles.title}>
          <ListRowLink
            href={`/accounts/${instance.slot}`}
            aria-label={status.accessibleName}
            className={styles.name}
          >
            {instance.name}
          </ListRowLink>
          <span className={styles.command}>{commandOf(view)}</span>
          <MonitoredBadge status={view.status} />
        </p>
        <p className={styles.status}>
          <StatusDot tone={status.tone} />
          <span className={styles.state} data-tone={status.tone}>
            {status.label}
          </span>
          {status.detail.length > 0 && (
            <span className={styles.detail}>{status.detail.join(' · ')}</span>
          )}
          <TeamRolesBadge account={instance.id} className={styles.roles} />
        </p>
        <AccountBrowserStatus status={actions.browser.status} />
        <AccountDesktopStatus status={actions.desktop.status} />
      </div>
      <AccountProxyLine view={view} className={styles.proxy} />
      <div className={styles.traffic}>
        {state.kind === 'running' && <TrafficReadout instance={instance.id} />}
      </div>
      <p
        className={styles.login}
        data-signed-in={signedInAs ? true : undefined}
        data-sign-in-ended={signInEnded ? true : undefined}
        title={signInEnded ? t('status.signInEnded') : undefined}
      >
        {signInEnded ? <CircleAlert aria-hidden="true" /> : <CircleUser aria-hidden="true" />}
        <span className={styles.email}>{signedInAs ?? t('status.notSignedIn')}</span>
      </p>
      <div className={styles.actions}>
        <IconButton
          label={t('browser.openFor', { name: instance.name })}
          icon={<Globe />}
          variant="secondary"
          isPending={actions.browser.busy}
          isDisabled={state.kind === 'deleting' || actions.browser.busy}
          onPress={actions.browser.open}
        />
        <IconButton
          label={t('desktopApp.openFor', { name: instance.name })}
          icon={<DesktopAppIcon />}
          variant="secondary"
          isPending={actions.desktop.busy}
          isDisabled={desktopIsDisabled(view, actions)}
          onPress={actions.openDesktop}
        />
        {active ? (
          <IconButton
            label={t('common.stop')}
            icon={<Square className={styles.filled} />}
            variant="secondary"
            className={styles.power}
            isPending={state.kind === 'stopping'}
            isDisabled={busy}
            onPress={actions.stop}
          />
        ) : (
          <IconButton
            label={t('common.start')}
            icon={<Play className={styles.filled} />}
            variant="secondary"
            className={styles.power}
            isDisabled={busy || !actions.canStart}
            onPress={actions.start}
          />
        )}
        <MenuTrigger>
          <IconButton label={menuLabel} icon={<Ellipsis />} />
          <Menu aria-label={menuLabel}>
            <AccountMenuItems view={view} actions={actions} />
          </Menu>
        </MenuTrigger>
      </div>

      {(state.kind === 'failed' ||
        networkCut ||
        signInEnded ||
        (pendingRestart && state.kind === 'running') ||
        browserHasNotice(actions.browser.status) ||
        desktopHasNotice(actions.desktop.status, view) ||
        showsSeatNotice ||
        showsDesktopTip) && (
        <div className={styles.notices}>
          <AccountBrowserNotice status={actions.browser.status} />
          <AccountDesktopNotice
            view={view}
            status={actions.desktop.status}
            onRetry={actions.openDesktop}
          />
          {signInEnded && (
            <div className={styles.signIn} role="status">
              <LogIn aria-hidden="true" className={styles.signInIcon} />
              <span className={styles.signInText}>
                {t('status.signInEndedNotice', { name: instance.name })}
              </span>
              <Button size="small" onPress={actions.openSignInTab}>
                {t('status.signInOpenTerminal')}
              </Button>
            </div>
          )}
          {state.kind === 'failed' && (
            <ErrorNotice
              error={state.error}
              instanceId={instance.id}
              title={t('overview.fixTitle', { name: instance.name })}
            />
          )}
          {networkCut && (
            <ErrorNotice
              error={networkCut}
              instanceId={instance.id}
              title={t('status.networkCut', { name: instance.name })}
            />
          )}
          {showsSeatNotice && (
            <AccountDesktopSeatNotice
              name={instance.name}
              onOpenTerminal={actions.openSignInTab}
              onDismiss={() => dismissDesktopSeatNotice(instance.id)}
            />
          )}
          {showsDesktopTip && <AccountDesktopTip />}
          {pendingRestart && state.kind === 'running' && (
            <div className={styles.restart}>
              <span>{t('overview.restartToApply')}</span>
              <Button size="small" onPress={actions.restart}>
                {t('common.restartNow')}
              </Button>
            </div>
          )}
        </div>
      )}
      <ContextMenu state={menuState} aria-label={instance.name}>
        <AccountMenuItems view={view} actions={actions} />
      </ContextMenu>
    </ListRow>
  );
}
