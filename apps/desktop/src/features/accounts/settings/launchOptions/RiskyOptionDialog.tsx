import { ShieldAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ClaudeLaunchOption } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { confirmText } from './optionText';

export interface RiskyOptionDialogProps {
  option: ClaudeLaunchOption;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  onConfirm: () => void;
}

/** Asked before an option that lets Claude do more without asking; cancelling changes nothing. */
export function RiskyOptionDialog({
  option,
  isOpen,
  onOpenChange,
  onConfirm,
}: RiskyOptionDialogProps) {
  const { t } = useTranslation();
  const text = confirmText(option, t);
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      tone="danger"
      icon={<ShieldAlert />}
      title={text.title}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            onPress={() => {
              close();
              onConfirm();
            }}
          >
            {t('accountSettings.launchOptions.risky.confirm')}
          </Button>
        </>
      )}
    >
      <p>{text.body}</p>
    </AlertDialog>
  );
}
