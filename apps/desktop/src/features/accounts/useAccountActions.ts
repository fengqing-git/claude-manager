import { useNavigate } from '@tanstack/react-router';
import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { useCurrentFolder } from '@/features/workspace/currentFolder';
import { useThisComputer } from '@/features/workspace/thisComputer';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import type { InstanceView } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { commandOf } from './accountStatus';
import { useAccountBrowser } from './browser/useAccountBrowser';
import { useAccountDesktop } from './desktop/useAccountDesktop';
import { useBothSides } from './startChoice/useBothSides';
import { useStartAccount } from './startChoice/useStartAccount';
import { useCantStart } from './useAccountStatus';

/**
 * The things a person can do to an account, shared by menus, rows, and toolbars. An account the
 * plan leaves out, a copy of a company seat the company keeps stopped here, or one whose sandbox
 * is being moved or on a missing disk, can't start (`canStart`, and `cantStart` says why); its
 * start and restart do nothing. Start opens the side the person picks or the account remembers
 * (桌面版 or 終端機版); opening one side while the other is in use reminds them first.
 */
export function useAccountActions(view: InstanceView) {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  const navigate = useNavigate();
  const dialogs = useDialogs();
  const showError = useErrorToast();
  const thisComputer = useThisComputer(view);
  const current = useCurrentFolder(view);
  const { id, slot } = view.instance;
  const cantStart = useCantStart(view);
  const canStart = cantStart === undefined;
  const browser = useAccountBrowser(id);
  const desktop = useAccountDesktop(id);
  const starter = useStartAccount();
  const sides = useBothSides(view);

  return useMemo(() => {
    const context = { instanceId: id };
    const report = (error: unknown) => showError(error, context);
    // On "This computer" when no folder is given; its folder is made the first time.
    const openClaudeTab = (folder?: string) => {
      if (folder) openTerminalTab(slot, 'claude', folder);
      else {
        void thisComputer().then((path) => {
          if (path) openTerminalTab(slot, 'claude', path);
        });
      }
      void navigate({ to: '/accounts/$slot', params: { slot } });
    };
    return {
      canStart,
      cantStart,
      browser,
      desktop,
      open: () => void navigate({ to: '/accounts/$slot', params: { slot } }),
      start: () => {
        if (canStart) starter.start(view, report);
      },
      /** Only the sandbox, for a page that needs it running rather than either side. */
      startSandbox: () => {
        if (canStart) starter.boot(view, report);
      },
      stop: () =>
        void client
          .call('instance.stop', { instance: id, force: false })
          .catch((error) => showError(error, context)),
      restart: () => {
        if (!canStart) return;
        void client
          .call('instance.restart', { instance: id, wait: false })
          .catch((error) => showError(error, context));
      },
      openDesktop: () => sides.beforeDesktop(desktop.open),
      /** A new conversation in the account's current folder, as its page would open one. */
      newClaudeTab: () =>
        sides.beforeTab(() => openClaudeTab(current.kind === 'project' ? current.path : undefined)),
      /** The terminal a notice asks the person to sign in from, beside 桌面版 on purpose. */
      openSignInTab: () => openClaudeTab(),
      copyCommand: async () => {
        const command = commandOf(view);
        await host.copyText(command);
        showToast({ title: t('account.commandCopied', { command }), tone: 'success' });
      },
      openSettings: () => dialogs.open({ kind: 'accountSettings', instanceId: id }),
      delete: () => dialogs.open({ kind: 'deleteAccount', instanceId: id }),
    };
  }, [
    canStart,
    cantStart,
    browser,
    desktop,
    starter,
    sides,
    client,
    host,
    navigate,
    dialogs,
    showError,
    thisComputer,
    current,
    id,
    slot,
    view,
    t,
  ]);
}
