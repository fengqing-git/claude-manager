import { Trash } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useRemovePasskey } from '@/ipc/mutations';
import type { Passkey } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';

export interface RemovePasskeyDialogProps extends ModalProps {
  passkey: Passkey;
  onRemoved: () => void;
}

/**
 * Names the passkey and says what removing it does here, and what it doesn't: the device keeps
 * it until it is deleted there. 取消 has the focus.
 */
export function RemovePasskeyDialog({ passkey, onRemoved, ...props }: RemovePasskeyDialogProps) {
  const { t } = useTranslation();
  const remove = useRemovePasskey({
    onSuccess() {
      props.onOpenChange(false);
      onRemoved();
      showToast({
        tone: 'success',
        title: t('accountSection.passkeys.removed', { name: passkey.name }),
      });
    },
  });
  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<Trash />}
      title={t('accountSection.passkeys.removeTitle', { name: passkey.name })}
      isDismissable={!remove.isPending}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={remove.isPending}
            onPress={() => remove.mutate({ id: passkey.id })}
          >
            {t('accountSection.passkeys.removeConfirm')}
          </Button>
        </>
      )}
    >
      <p>{t('accountSection.passkeys.removeBody')}</p>
      {remove.error && <ErrorNotice error={toApiError(remove.error)} />}
    </AlertDialog>
  );
}
