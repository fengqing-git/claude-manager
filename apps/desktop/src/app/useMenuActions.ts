import { useNavigate } from '@tanstack/react-router';
import { useEffect } from 'react';
import { useHost } from '@/ipc/DaemonProvider';
import { isMenuAction, MENU_ACTIONS } from './menuActions';
import { triggerShortcut } from './shortcuts';

/**
 * Runs the native menu bar's items: page actions like their shortcuts, accounts by slot, the
 * menu bar extra's phone remote rows, which open 「設定 › 手機」 (a pairing request there opens
 * its sheet by itself), and its row of the tasks that need the person (and their notification),
 * which open 「協作」.
 */
export function useMenuActions(): void {
  const host = useHost();
  const navigate = useNavigate();
  useEffect(
    () =>
      host.onMenuAction(({ action, slot }) => {
        if (action === 'openAccount' && slot !== undefined) {
          void navigate({ to: '/accounts/$slot', params: { slot } });
        } else if (action === 'openPhoneSettings') {
          void navigate({ to: '/settings/$section', params: { section: 'phone' } });
        } else if (action === 'openTeam') {
          void navigate({ to: '/team', search: { tab: 'chat' } });
        } else if (isMenuAction(action)) {
          triggerShortcut(MENU_ACTIONS[action]);
        }
      }),
    [host, navigate],
  );
}
