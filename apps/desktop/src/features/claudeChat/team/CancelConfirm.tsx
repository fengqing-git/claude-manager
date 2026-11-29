import { memo } from 'react';
import { useTranslation } from 'react-i18next';
import { ConfirmDialog } from '../kit/ConfirmDialog';

/**
 * Asks before cancelling. Memoized with steady callbacks, so the step updates that redraw the
 * card leave the open dialog and its buttons alone.
 */
export const CancelConfirm = memo(function CancelConfirm({
  isOpen,
  title,
  helper,
  onOpenChange,
  onConfirm,
}: {
  isOpen: boolean;
  title: string;
  helper: string;
  onOpenChange: (isOpen: boolean) => void;
  onConfirm: () => void;
}) {
  const { t } = useTranslation();
  return (
    <ConfirmDialog
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      title={t('team.card.cancelTitle', { title })}
      body={t('team.card.cancelBody', { helper })}
      confirmLabel={t('team.card.cancelConfirm')}
      dismissLabel={t('team.card.cancelKeep')}
      isDanger
      onConfirm={onConfirm}
    />
  );
});
