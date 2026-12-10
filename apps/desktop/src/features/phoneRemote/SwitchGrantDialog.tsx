import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { toApiError } from '@/ipc/errors';
import { isWindows } from '@/lib/platform';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { showToast } from '@/ui/Toast';
import { PresenceNote } from './PresenceNote';
import {
  type PresencePurpose,
  type PresenceState,
  presenceProblem,
  unverifiedHint,
} from './presence';

export interface SwitchGrantDialogProps {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  icon: ReactNode;
  title: string;
  /** The button that grants it, in the warning style. */
  confirmLabel: string;
  /** The notification's title when this computer had nothing to verify with. */
  grantedTitle: string;
  purpose: PresencePurpose;
  /** Turns the switch on; resolves once the daemon did, after the system verified the person. */
  grant: () => Promise<{ isUnverified?: boolean }>;
  children: ReactNode;
}

/**
 * Asks before one of a phone's riskier switches goes on. Confirming has the system verify the
 * person, and the dialog stays while it does: it says so, and why nothing changed when it let
 * nothing through, so the same button tries again. A computer with nothing to verify with turns
 * it on with the app's confirmation alone, and a notification says so.
 */
export function SwitchGrantDialog({
  isOpen,
  onOpenChange,
  icon,
  title,
  confirmLabel,
  grantedTitle,
  purpose,
  grant,
  children,
}: SwitchGrantDialogProps) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const [presence, setPresence] = useState<PresenceState | null>(null);
  const isWaiting = presence?.kind === 'waiting';

  const close = () => {
    setPresence(null);
    onOpenChange(false);
  };

  const confirm = async () => {
    setPresence({ kind: 'waiting' });
    try {
      const granted = await grant();
      close();
      if (granted.isUnverified) {
        showToast({
          tone: 'warn',
          title: grantedTitle,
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
      icon={icon}
      title={title}
      actions={() => (
        <>
          <Button onPress={close} isDisabled={isWaiting} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button variant="destructive" isPending={isWaiting} onPress={() => void confirm()}>
            {confirmLabel}
          </Button>
        </>
      )}
    >
      {children}
      {presence && <PresenceNote state={presence} purpose={purpose} />}
    </AlertDialog>
  );
}
