import { Unplug } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { Clipped } from '@/features/store/community/Clipped';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import type { AskedUpdate } from './useUpdateGate';

/** Asks before an update that ends the session its plugin hosts (`useUpdateGate`). */
export function EndsSessionDialog({ asked, ...props }: ModalProps & { asked: AskedUpdate | null }) {
  const { t } = useTranslation();
  if (!asked) return null;
  return (
    <AlertDialog
      {...props}
      icon={<Unplug />}
      title={<Clipped>{t('plugins.update.endsSession.title', { name: asked.name })}</Clipped>}
      actions={(close) => (
        <>
          <Button autoFocus onPress={close}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="primary"
            onPress={() => {
              close();
              asked.update();
            }}
          >
            {t('plugins.update.install')}
          </Button>
        </>
      )}
    >
      {t(`plugins.update.endsSession.${asked.isCertain ? 'message' : 'unsure'}`)}
    </AlertDialog>
  );
}
