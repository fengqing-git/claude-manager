import { useNavigate } from '@tanstack/react-router';
import { useInstances } from '@/ipc/queries';
import { useDialogs } from './dialogs';
import { setSidebarHidden } from './SidebarToggle';
import { accountShortcut, SHORTCUTS, useShortcuts } from './shortcuts';
import { useUiPreferences } from './uiPreferences';

/** Shortcuts that work on every page: accounts, settings, sidebar, sharing. */
export function useGlobalShortcuts(): void {
  const navigate = useNavigate();
  const dialogs = useDialogs();
  const { sidebarCollapsed } = useUiPreferences();
  const { data: instances } = useInstances();
  const accounts = instances?.slice(0, 9) ?? [];
  useShortcuts([
    { shortcut: SHORTCUTS.newAccount, run: () => dialogs.open({ kind: 'newAccount' }) },
    { shortcut: SHORTCUTS.overview, run: () => void navigate({ to: '/accounts' }) },
    ...accounts.map((view, index) => ({
      shortcut: accountShortcut(index + 1),
      run: () => void navigate({ to: '/accounts/$slot', params: { slot: view.instance.slot } }),
    })),
    {
      shortcut: SHORTCUTS.settings,
      run: () => void navigate({ to: '/settings/$section', params: { section: 'general' } }),
    },
    {
      shortcut: SHORTCUTS.sidebar,
      run: () => setSidebarHidden(!sidebarCollapsed),
    },
    { shortcut: SHORTCUTS.shareFolder, run: () => dialogs.open({ kind: 'shareFolder' }) },
  ]);
}
