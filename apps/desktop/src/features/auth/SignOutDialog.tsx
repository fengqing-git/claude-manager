import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isActive } from '@/features/accounts/accountStatus';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useRemoteStatus } from '@/features/phoneRemote/useRemoteStatus';
import { toApiError } from '@/ipc/errors';
import { useAuthMutation } from '@/ipc/mutations';
import { useInstances } from '@/ipc/queries';
import type { ApiError } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';

/**
 * Asks before signing out: running accounts stop, and every phone paired with this computer is
 * unpaired, so both are said and either makes 登出 red.
 */
export function SignOutDialog(props: ModalProps) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  // A daemon without phone remote control answers with an error: there are no phones to lose.
  const { data: remote } = useRemoteStatus();
  const [error, setError] = useState<ApiError | null>(null);
  const running = (instances ?? []).filter((view) => isActive(view.status.state)).length;
  const phones = remote?.phones.length ?? 0;
  const isDestructive = running > 0 || phones > 0;
  const signOut = useAuthMutation('auth.logout', {
    onMutate: () => setError(null),
    onSuccess: () => props.onOpenChange(false),
    onError: (failure) => setError(toApiError(failure)),
  });
  return (
    <AlertDialog
      {...props}
      title={t('signOut.title')}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant={isDestructive ? 'destructive' : 'primary'}
            isPending={signOut.isPending}
            onPress={() => signOut.mutate(null)}
          >
            {t('signOut.confirm')}
          </Button>
        </>
      )}
    >
      {isDestructive || error ? (
        <>
          {running > 0 && <p>{t('signOut.running', { count: running })}</p>}
          {phones > 0 && <p>{t('signOut.phones', { count: phones })}</p>}
          {error && <ErrorNotice error={error} />}
        </>
      ) : undefined}
    </AlertDialog>
  );
}
