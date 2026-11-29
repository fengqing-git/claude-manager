import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import { isActive } from '@/features/accounts/accountStatus';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { selectWaitingMessageCount } from '@/features/claudeChat/hostSeam';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { saveHeldChats } from '@/features/terminal/chatHosting';
import { chatHostOf } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { QuitRequest } from '@/ipc/client';
import { useHost } from '@/ipc/DaemonProvider';
import { useUpdatePreferences } from '@/ipc/mutations';
import { useInstances, usePreferences } from '@/ipc/queries';
import { isWindows } from '@/lib/platform';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { SHORTCUTS, useShortcuts } from './shortcuts';

/** What ⌘Q does, for the screens that offer quitting as a button. Set while the dialog is mounted. */
let quitRequested: ((request: QuitRequest) => void) | null = null;

/** Quits the way ⌘Q does: asking first when accounts are running, as the person chose. */
export function requestQuit(): void {
  quitRequested?.({ stopAll: false });
}

/**
 * ⌘Q: quitting the app never has to stop accounts. Ask whether running ones should keep
 * going in the background, unless the person already chose once and for all. ⌥⌘Q stops
 * them all and quits; the dialog then shows the accounts winding down.
 */
export function QuitDialog() {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const { data: instances } = useInstances();
  const { data: preferences } = usePreferences();
  const updatePreferences = useUpdatePreferences();
  const tabIds = useTerminalStore(useShallow((state) => Object.keys(state.tabs)));
  const waitingMessages = useChatStore(selectWaitingMessageCount);
  const [isOpen, setOpen] = useState(false);
  const [dontAsk, setDontAsk] = useState(false);
  const [isStopping, setStopping] = useState(false);

  const running = instances?.filter((view) => isActive(view.status.state)).length ?? 0;
  const behavior = preferences?.quitBehavior ?? 'ask';
  // The background service holds chat tabs on; the window's other tabs end with it.
  const heldCount = tabIds.filter((id) => chatHostOf(id) !== null).length;
  const message =
    heldCount === 0
      ? tabIds.length > 0
        ? 'quit.messageWithTabs'
        : 'quit.message'
      : heldCount < tabIds.length
        ? 'quit.messageWithChatsAndTabs'
        : 'quit.messageWithChats';

  const quit = async () => {
    await saveHeldChats();
    useTerminalStore.getState().closeAll();
    host.quit({ stopAll: false }).catch(showError);
  };

  const stopAllAndQuit = async () => {
    setStopping(true);
    setOpen(true);
    void host.showWindow();
    try {
      // Stopped, the chats come back interrupted: what they had waiting comes back with them.
      await saveHeldChats();
      useTerminalStore.getState().closeAll();
      // Resolves only if stopping failed; otherwise the app is gone.
      await host.quit({ stopAll: true });
    } catch (error) {
      showError(error);
    } finally {
      setStopping(false);
      setOpen(false);
    }
  };

  const remember = (choice: 'keep' | 'stop') => {
    if (dontAsk) updatePreferences.mutate({ quitBehavior: choice });
  };

  const onQuitRequest = useRef<(request: QuitRequest) => void>(() => {});
  onQuitRequest.current = ({ stopAll }) => {
    if (isStopping) return;
    if (running === 0) void quit();
    else if (stopAll || behavior === 'stop') void stopAllAndQuit();
    else if (behavior === 'keep') void quit();
    else {
      setDontAsk(false);
      setOpen(true);
      void host.showWindow();
    }
  };
  useEffect(() => host.onQuitRequested((request) => onQuitRequest.current(request)), [host]);
  useEffect(() => {
    quitRequested = (request) => onQuitRequest.current(request);
    return () => {
      quitRequested = null;
    };
  }, []);
  // The menu bar takes ⌘Q on macOS; on Windows it only shows the keys, which the page handles.
  useShortcuts(
    [{ shortcut: SHORTCUTS.quit, run: () => onQuitRequest.current({ stopAll: false }) }],
    isWindows(),
  );

  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (!isStopping) setOpen(open);
      }}
      title={isStopping ? t('quit.stopping') : t('quit.title', { count: running })}
      actions={(close) =>
        isStopping ? (
          <Button variant="primary" isPending>
            {t('quit.stopAll')}
          </Button>
        ) : (
          <>
            <Button onPress={close}>{t('common.cancel')}</Button>
            <Button
              onPress={() => {
                remember('stop');
                void stopAllAndQuit();
              }}
            >
              {t('quit.stopAll')}
            </Button>
            <Button
              variant="primary"
              autoFocus
              onPress={() => {
                remember('keep');
                close();
                void quit();
              }}
            >
              {t('quit.keepRunning')}
            </Button>
          </>
        )
      }
    >
      {isStopping ? (
        <p aria-live="polite">{t('quit.stoppingCount', { count: running })}</p>
      ) : (
        <>
          <p>{t(message)}</p>
          {waitingMessages > 0 && <p>{t('quit.waitingMessages', { count: waitingMessages })}</p>}
          <Checkbox isSelected={dontAsk} onChange={setDontAsk}>
            {t('quit.dontAskAgain')}
          </Checkbox>
        </>
      )}
    </AlertDialog>
  );
}
