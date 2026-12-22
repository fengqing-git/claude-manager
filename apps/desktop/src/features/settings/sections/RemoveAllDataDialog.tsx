import { useNavigate } from '@tanstack/react-router';
import { Trash } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { DeleteLater } from '@/features/accounts/disk/DeleteLater';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { restartOnboarding } from '@/features/onboarding/onboardingSession';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import { type ApiError, RESET_CONFIRMATION } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { TextField } from '@/ui/TextField';
import { showToast } from '@/ui/Toast';

/** The most destructive action in the app, behind a typed confirmation. */
export function RemoveAllDataDialog(props: ModalProps) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const [typed, setTyped] = useState('');
  const [error, setError] = useState<ApiError | null>(null);
  const phrase = t('settings.about.removeAllPhrase');
  const reset = useDaemonMutation('system.reset', {
    onSuccess: () => {
      props.onOpenChange(false);
      showToast({ title: t('settings.about.removedAll'), tone: 'success' });
      // Everything is gone but the downloads: set up again from the first step.
      restartOnboarding();
      void navigate({ to: '/welcome', search: { step: 'welcome' }, replace: true });
    },
    onError: (failure) => setError(toApiError(failure)),
  });
  const matches = typed.trim() === phrase;
  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<Trash />}
      title={t('settings.about.removeAllTitle')}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isDisabled={!matches}
            isPending={reset.isPending}
            onPress={() => reset.mutate({ confirm: RESET_CONFIRMATION })}
          >
            {t('settings.about.removeAllConfirm')}
          </Button>
        </>
      )}
    >
      <p>
        {t(isWindows() ? 'settings.about.windows.removeAllBody' : 'settings.about.removeAllBody')}
      </p>
      <DeleteLater />
      <TextField
        label={t('settings.about.removeAllLabel', { phrase })}
        value={typed}
        onChange={setTyped}
        autoComplete="off"
      />
      {error && <ErrorNotice error={error} />}
    </AlertDialog>
  );
}
