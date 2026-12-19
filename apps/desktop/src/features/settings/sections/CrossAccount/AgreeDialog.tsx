import { Copy } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';

export interface AgreeDialogProps {
  name: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  onAgree: () => void;
}

/** Asked before the app answers for an organization's accounts; cancelling changes nothing. */
export function AgreeDialog({ name, isOpen, onOpenChange, onAgree }: AgreeDialogProps) {
  const { t } = useTranslation();
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      icon={<Copy />}
      title={t('crossAccount.settings.confirm.title')}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant="primary"
            onPress={() => {
              close();
              onAgree();
            }}
          >
            {t('crossAccount.settings.confirm.agree')}
          </Button>
        </>
      )}
    >
      <p>{t('crossAccount.settings.confirm.body', { name })}</p>
      <p>{t('crossAccount.settings.confirm.copies')}</p>
      <p>{t('crossAccount.settings.confirm.turnOff')}</p>
    </AlertDialog>
  );
}
