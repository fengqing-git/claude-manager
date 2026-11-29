import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemonMutation } from '@/ipc/mutations';
import { useComponents } from '@/ipc/queries';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { SettingsGroup } from '@/ui/SettingsGroup';
import { ComponentCard } from './ComponentCard';
import common from './settings.module.css';

export function ComponentsSettings() {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const { data: components } = useComponents();
  const [confirmRemove, setConfirmRemove] = useState(false);
  const onError = (error: unknown) => showError(error);
  const install = useDaemonMutation('components.install', { onError });
  const cancel = useDaemonMutation('components.cancel', { onError });
  const remove = useDaemonMutation('components.remove', {
    onError,
    onSettled: () => setConfirmRemove(false),
  });
  const linux = components?.find((component) => component.id === 'linux');

  return (
    <div className={common.stack}>
      {linux && (
        <SettingsGroup>
          <ComponentCard
            name={t('settings.components.linux')}
            component={linux}
            isBusy={install.isPending || cancel.isPending || remove.isPending}
            onInstall={() => install.mutate({ id: 'linux' })}
            onCancel={() => cancel.mutate({ id: 'linux' })}
            onRemove={() => setConfirmRemove(true)}
          />
        </SettingsGroup>
      )}
      <AlertDialog
        isOpen={confirmRemove}
        onOpenChange={setConfirmRemove}
        tone="danger"
        title={t('settings.components.removeTitle')}
        actions={(close) => (
          <>
            <Button onPress={close} autoFocus>
              {t('common.cancel')}
            </Button>
            <Button
              variant="destructive"
              isPending={remove.isPending}
              onPress={() => remove.mutate({ id: 'linux' })}
            >
              {t('settings.components.removeConfirm')}
            </Button>
          </>
        )}
      >
        <p>{t('settings.components.removeBody')}</p>
      </AlertDialog>
    </div>
  );
}
