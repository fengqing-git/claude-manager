import { ShieldAlert } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { toApiError } from '@/ipc/errors';
import type { PairedPhone } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { showToast } from '@/ui/Toast';
import { PresenceNote } from './PresenceNote';
import { type PresenceState, presenceProblem, unverifiedHint } from './presence';
import type { useRemoteActions } from './useRemoteActions';

export interface FullAccessDialogProps {
  phone: PairedPhone;
  actions: ReturnType<typeof useRemoteActions>;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}

/**
 * 「要讓「…」使用完整訪問權限嗎？」. Confirming has the system verify the person, and the dialog
 * stays while it does: it says so, and why nothing changed when it let nothing through, so
 * the same button tries again. A computer with nothing to verify with gives full access on the
 * app's confirmation alone, and a notification says so.
 */
export function FullAccessDialog({ phone, actions, isOpen, onOpenChange }: FullAccessDialogProps) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const [presence, setPresence] = useState<PresenceState | null>(null);
  const isWaiting = presence?.kind === 'waiting';

  const close = () => {
    setPresence(null);
    onOpenChange(false);
  };

  const grant = async () => {
    setPresence({ kind: 'waiting' });
    try {
      const granted = await actions.grantFullAccess(phone);
      close();
      if (granted.isUnverified) {
        showToast({
          tone: 'warn',
          title: t('settings.phone.fullAccess.granted', { name: phone.name }),
          description: t(unverifiedHint(isWindows())),
        });
      }
    } catch (error) {
      const problem = presenceProblem(toApiError(error));
      if (problem) {
        setPresence(problem);
        return;
      }
      close();
      showError(error);
    }
  };

  return (
    <AlertDialog
      isOpen={isOpen}
      // The system's dialog is up meanwhile; the answer decides what this one does.
      onOpenChange={(open) => {
        if (open) onOpenChange(true);
        else if (!isWaiting) close();
      }}
      icon={<ShieldAlert />}
      title={t('settings.phone.fullAccess.title', { name: phone.name })}
      actions={() => (
        <>
          <Button onPress={close} isDisabled={isWaiting} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button variant="destructive" isPending={isWaiting} onPress={() => void grant()}>
            {t('settings.phone.fullAccess.confirm')}
          </Button>
        </>
      )}
    >
      <p>{t('settings.phone.fullAccess.body')}</p>
      {presence && <PresenceNote state={presence} purpose="fullAccess" />}
    </AlertDialog>
  );
}
