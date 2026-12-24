import { MessageSquarePlus } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { CrewGoal } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { useTakeOver } from './useTakeOver';

/** Asks before the goal's conversation is left for a new one. */
export function TakeOverDialog({
  goal,
  isOpen,
  onOpenChange,
}: {
  goal: CrewGoal;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}) {
  const { t } = useTranslation();
  const { bytes } = useFormat();
  const { takeOver, isPending } = useTakeOver(goal);
  // Waiting for a lead, rather than on one that could not get ready, or for the person.
  const away = goal.state === 'waiting' ? goal.waiting?.reason : undefined;
  const isAway = away !== undefined && away !== 'claude_not_ready';
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      tone="info"
      icon={<MessageSquarePlus />}
      title={t('crew.anew.ask')}
      isDismissable={!isPending}
      actions={(close) => (
        <>
          <Button autoFocus onPress={close} isDisabled={isPending}>
            {t('common.cancel')}
          </Button>
          <Button variant="primary" isPending={isPending} onPress={() => takeOver(close)}>
            {t('crew.anew.confirm')}
          </Button>
        </>
      )}
    >
      <p>{t('crew.anew.body')}</p>
      {goal.record && <p>{t('crew.anew.size', { size: bytes(goal.record.bytes) })}</p>}
      {goal.state === 'running' && <p>{t('crew.anew.afterTurn')}</p>}
      {isAway && <p>{t('crew.anew.whenTaken')}</p>}
    </AlertDialog>
  );
}
