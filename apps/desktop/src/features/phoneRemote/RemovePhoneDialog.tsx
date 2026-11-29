import { useQueryClient } from '@tanstack/react-query';
import { Trash } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import type { PairedPhone, RemoteStatus } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import styles from './PhoneSheet.module.css';
import { remoteKeys } from './useRemoteStatus';

export interface RemovePhoneDialogProps extends ModalProps {
  phone: PairedPhone;
  onRemoved?: () => void;
}

/**
 * Says what removing does — the phone is cut off at once and must be added again — and offers
 * 「手機遺失」, checked to begin with, which also has the server sign it out everywhere. 取消 has
 * the focus.
 */
export function RemovePhoneDialog({ phone, onRemoved, ...props }: RemovePhoneDialogProps) {
  const { t } = useTranslation();
  const cache = useQueryClient();
  // Signing out too is the safe default: a lost or given-away phone otherwise stays signed in.
  const [isLost, setLost] = useState(true);
  const remove = useDaemonMutation('remote.phoneRemove', {
    onSuccess: ({ isSignedOut }, { signOut }) => {
      cache.setQueryData<RemoteStatus>(
        remoteKeys.status,
        (status) =>
          status && { ...status, phones: status.phones.filter((known) => known.id !== phone.id) },
      );
      cache.removeQueries({ queryKey: remoteKeys.activity(phone.id) });
      props.onOpenChange(false);
      onRemoved?.();
      if (signOut && !isSignedOut) {
        showToast({
          tone: 'warn',
          title: t('settings.phone.remove.signOutFailed', { name: phone.name }),
        });
      } else {
        showToast({
          tone: 'success',
          title: t(signOut ? 'settings.phone.remove.doneSignedOut' : 'settings.phone.remove.done', {
            name: phone.name,
          }),
        });
      }
    },
  });

  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<Trash />}
      title={t('settings.phone.remove.title', { name: phone.name })}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={remove.isPending}
            onPress={() => remove.mutate({ phone: phone.id, signOut: isLost })}
          >
            {t('settings.phone.remove.confirm')}
          </Button>
        </>
      )}
    >
      <p>{t('settings.phone.remove.body')}</p>
      <Checkbox
        className={styles.lost}
        isSelected={isLost}
        onChange={setLost}
        description={t('settings.phone.remove.lostDetail')}
      >
        {t('settings.phone.remove.lost')}
      </Checkbox>
      {remove.error && <ErrorNotice error={toApiError(remove.error)} />}
    </AlertDialog>
  );
}
