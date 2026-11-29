import { LogOut } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { PhoneNotice } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';

export interface SignOutPhoneDialogProps extends ModalProps {
  notice: PhoneNotice;
  isPending: boolean;
  onConfirm: () => void;
}

/**
 * Before a phone that signed in to the member is signed out everywhere: what that does, and
 * that a phone paired here goes too. 取消 has the focus.
 */
export function SignOutPhoneDialog({
  notice,
  isPending,
  onConfirm,
  ...props
}: SignOutPhoneDialogProps) {
  const { t } = useTranslation();
  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<LogOut />}
      title={
        notice.name
          ? t('settings.phone.notice.confirm.title', { name: notice.name })
          : t('settings.phone.notice.confirm.titleUnnamed')
      }
      actions={(close) => (
        <>
          <Button onPress={close} isDisabled={isPending} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button variant="destructive" isPending={isPending} onPress={onConfirm}>
            {t('settings.phone.notice.confirm.action')}
          </Button>
        </>
      )}
    >
      <p>{t('settings.phone.notice.confirm.body')}</p>
      {notice.phone && <p>{t('settings.phone.notice.confirm.paired')}</p>}
    </AlertDialog>
  );
}
