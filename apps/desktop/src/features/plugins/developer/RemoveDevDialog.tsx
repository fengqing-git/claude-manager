import { Trash } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { Clipped } from '@/features/store/community/Clipped';
import { calmMarks } from '@/features/store/community/memberText';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import styles from './DeveloperSettings.module.css';
import { useDevRemove } from './useDevActions';

/**
 * Asks before removing a plugin loaded from a folder, and whether its data goes too. Kept, the
 * data is there again the next time a folder with its slug is loaded. The folder is untouched.
 */
export function RemoveDevDialog({
  plugin,
  ...props
}: ModalProps & { plugin: { id: string; name: string } }) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const remove = useDevRemove();
  const [deleteData, setDeleteData] = useState(false);

  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<Trash />}
      title={<Clipped>{t('developer.remove.title', { name: plugin.name })}</Clipped>}
      isDismissable={!remove.isPending}
      actions={(close) => (
        <>
          <Button autoFocus isDisabled={remove.isPending} onPress={close}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={remove.isPending}
            onPress={() =>
              remove.mutate(
                { plugin: plugin.id, deleteData },
                {
                  onSuccess: () =>
                    showToast({
                      title: t('developer.remove.done', { name: calmMarks(plugin.name) }),
                      tone: 'success',
                    }),
                  onError: (error) => showError(error),
                  onSettled: close,
                },
              )
            }
          >
            {t('developer.remove.confirm')}
          </Button>
        </>
      )}
    >
      <p className={styles.dialogText}>{t('developer.remove.message')}</p>
      <Checkbox
        className={styles.deleteData}
        isSelected={deleteData}
        isDisabled={remove.isPending}
        onChange={setDeleteData}
        description={t('developer.remove.deleteDataHint')}
      >
        {t('developer.remove.deleteData')}
      </Checkbox>
    </AlertDialog>
  );
}
