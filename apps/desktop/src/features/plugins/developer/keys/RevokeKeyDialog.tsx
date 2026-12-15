import { useQueryClient } from '@tanstack/react-query';
import { Ban } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { Clipped } from '@/features/store/community/Clipped';
import { calmMarks } from '@/features/store/community/memberText';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import type { DeveloperKey } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { devKeys } from '../devKeys';
import styles from './Keys.module.css';
import { useUpdateKeyList } from './useDeveloperKeys';
import { useKeyText } from './useKeyText';

export interface RevokeKeyDialogProps extends ModalProps {
  member: string;
  devKey: DeveloperKey;
}

/**
 * Names the key, with the characters that tell it apart, and says what revoking does: Claude Code
 * using it is turned away at once, and the key stays listed as revoked. 取消 has the focus.
 */
export function RevokeKeyDialog({ member, devKey, ...props }: RevokeKeyDialogProps) {
  const { t } = useTranslation();
  const cache = useQueryClient();
  const text = useKeyText();
  const updateList = useUpdateKeyList(member);
  const revoke = useDaemonMutation('developer.revokeKey', {
    onSuccess: (revoked) => {
      updateList(revoked);
      props.onOpenChange(false);
      showToast({
        tone: 'success',
        title: t('developer.keys.revokeDialog.done', { name: calmMarks(devKey.name) }),
      });
    },
    // Revoked or gone elsewhere meanwhile: the list says how it stands now.
    onError: () => void cache.invalidateQueries({ queryKey: devKeys.keys(member) }),
  });

  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<Ban />}
      title={<Clipped>{t('developer.keys.revokeDialog.title', { name: devKey.name })}</Clipped>}
      isDismissable={!revoke.isPending}
      actions={(close) => (
        <>
          <Button autoFocus isDisabled={revoke.isPending} onPress={close}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={revoke.isPending}
            onPress={() => revoke.mutate({ id: devKey.id })}
          >
            {t('developer.keys.revokeDialog.confirm')}
          </Button>
        </>
      )}
    >
      <p className={styles.dialogKey}>
        <code>{devKey.prefix}…</code>
        <span aria-hidden="true"> · </span>
        {text.scopes(devKey.scopes)}
      </p>
      <p className={styles.dialogText}>{t('developer.keys.revokeDialog.body')}</p>
      {revoke.error && <ErrorNotice error={toApiError(revoke.error)} />}
    </AlertDialog>
  );
}
