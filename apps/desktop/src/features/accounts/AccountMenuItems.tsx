import {
  Copy,
  Globe,
  PanelTopClose,
  Play,
  RotateCw,
  Settings2,
  Sparkle,
  Square,
  Trash,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { SHORTCUTS } from '@/app/shortcuts';
import type { InstanceView } from '@/ipc/types';
import { MenuItem, MenuSeparator } from '@/ui/Menu';
import { isActive } from './accountStatus';
import { DesktopAppIcon } from './desktop/desktopIcon';
import { desktopIsDisabled } from './desktop/desktopText';
import type { useAccountActions } from './useAccountActions';

export interface AccountMenuItemsProps {
  view: InstanceView;
  actions: ReturnType<typeof useAccountActions>;
  /** Shortcuts apply to the current account only, so hide them elsewhere. */
  showShortcuts?: boolean;
}

/** Account actions shared by the row, workspace and sidebar menus. */
export function AccountMenuItems({ view, actions, showShortcuts }: AccountMenuItemsProps) {
  const { t } = useTranslation();
  const { state } = view.status;
  const active = isActive(state);
  const busy = state.kind === 'stopping' || state.kind === 'deleting';
  return (
    <>
      <MenuItem
        id="start"
        icon={<Play />}
        shortcut={showShortcuts ? SHORTCUTS.start.display : undefined}
        isDisabled={active || busy || !actions.canStart}
        onAction={actions.start}
      >
        {t('common.start')}
      </MenuItem>
      <MenuItem
        id="stop"
        icon={<Square />}
        shortcut={showShortcuts ? SHORTCUTS.stop.display : undefined}
        isDisabled={!active || busy}
        onAction={actions.stop}
      >
        {t('common.stop')}
      </MenuItem>
      <MenuItem
        id="restart"
        icon={<RotateCw />}
        isDisabled={state.kind !== 'running' || !actions.canStart}
        onAction={actions.restart}
      >
        {t('common.restart')}
      </MenuItem>
      <MenuSeparator />
      <MenuItem
        id="openBrowser"
        icon={<Globe />}
        isDisabled={state.kind === 'deleting' || actions.browser.busy}
        onAction={actions.browser.open}
      >
        {t(actions.browser.isGuest ? 'browser.guest.open' : 'browser.open')}
      </MenuItem>
      {/* An account's Chrome is closed from its own windows. */}
      {!actions.browser.isGuest && (
        <MenuItem
          id="closeBrowser"
          icon={<PanelTopClose />}
          isDisabled={actions.browser.status?.state !== 'running' || actions.browser.busy}
          onAction={actions.browser.close}
        >
          {t('browser.close')}
        </MenuItem>
      )}
      <MenuItem
        id="openDesktop"
        icon={<DesktopAppIcon />}
        detail={view.status.monitored ? t('desktopApp.monitoredHint') : undefined}
        isDisabled={desktopIsDisabled(view, actions)}
        onAction={actions.openDesktop}
      >
        {t('desktopApp.open')}
      </MenuItem>
      <MenuSeparator />
      <MenuItem
        id="newClaudeTab"
        icon={<Sparkle />}
        shortcut={showShortcuts ? SHORTCUTS.claudeTab.display : undefined}
        isDisabled={busy}
        onAction={actions.newClaudeTab}
      >
        {t('account.newClaudeTab')}
      </MenuItem>
      <MenuItem id="copyCommand" icon={<Copy />} onAction={() => void actions.copyCommand()}>
        {t('account.copyCommand')}
      </MenuItem>
      <MenuSeparator />
      <MenuItem id="settings" icon={<Settings2 />} onAction={actions.openSettings}>
        {t('account.settings')}
      </MenuItem>
      <MenuItem
        id="delete"
        icon={<Trash />}
        isDestructive
        isDisabled={state.kind === 'deleting'}
        onAction={actions.delete}
      >
        {t('account.delete')}
      </MenuItem>
    </>
  );
}
