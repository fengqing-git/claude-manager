import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Button, type ButtonSize } from '@/ui/Button';
import { useChatsInProgress } from './chatsInProgress';
import { InstallConfirmDialog } from './InstallConfirmDialog';
import { IDLE } from './updateWait';
import { setUpdateWait, useUpdateWait, waitForTurns } from './updateWaitStore';
import type { AppUpdate } from './useAppUpdate';

export interface UpdateActionProps {
  update: AppUpdate;
  size?: ButtonSize;
  /** The person chose to wait for the turns to end: the place that holds the button may close. */
  onWaitStarted?: () => void;
}

/**
 * The one button the update needs right now: 「更新」 downloads it, 「安裝並重新開啟」 installs it,
 * after asking when accounts are running, sandboxes move or conversations are in progress.
 */
export function UpdateAction({ update, size, onWaitStarted }: UpdateActionProps) {
  const { t } = useTranslation();
  const [isConfirming, setConfirming] = useState(false);
  const chats = useChatsInProgress();
  const wait = useUpdateWait();
  const { step } = update;
  if (step === 'ready' || step === 'downloading') {
    // Installing again can't work where the app is; the error's own button moves it.
    const isStuck = update.error?.code === 'update_location_read_only';
    const isWaitInstalling = wait.kind === 'installing';
    const install = () => {
      // Asking again replaces what the last wait came to; a wait still going goes on meanwhile.
      if (wait.kind === 'stopped' || wait.kind === 'failed') setUpdateWait(IDLE);
      if (update.running > 0 || update.moves > 0 || chats.length > 0) {
        setConfirming(true);
      } else {
        setUpdateWait(IDLE);
        void update.install();
      }
    };
    const startWait = () => {
      const version = update.latest?.version;
      if (!version) return;
      waitForTurns(version, update.status?.required === true, chats);
      setConfirming(false);
      onWaitStarted?.();
    };
    return (
      <>
        <Button
          variant={isStuck ? 'secondary' : 'primary'}
          size={size}
          isDisabled={step !== 'ready' || isWaitInstalling}
          isPending={(update.isInstalling && !isConfirming) || isWaitInstalling}
          onPress={install}
        >
          {t('appUpdate.install')}
        </Button>
        {isConfirming && (
          <InstallConfirmDialog
            isOpen
            onOpenChange={setConfirming}
            running={update.running}
            moves={update.moves}
            chats={chats}
            isRequired={update.status?.required === true}
            isInstalling={update.isInstalling || isWaitInstalling}
            update={update}
            onInstall={() => {
              setUpdateWait(IDLE);
              void update.install().then(() => setConfirming(false));
            }}
            onWait={startWait}
          />
        )}
      </>
    );
  }
  return (
    <Button
      variant="primary"
      size={size}
      isDisabled={step === 'none' || step === 'checking'}
      isPending={update.isStartingDownload}
      onPress={update.download}
    >
      {t(step === 'failed' ? 'common.retry' : 'appUpdate.update')}
    </Button>
  );
}
