import { useTranslation } from 'react-i18next';
import { useChatStore } from '../chatStore';
import { ConfirmDialog } from '../kit/ConfirmDialog';
import { hasProgramEach, providerName } from '../provider';
import { useTabProvider } from '../tabProvider';

export function useRunningTasks(tabId: string): number {
  return useChatStore(
    (state) => state.chats[tabId]?.tasks.filter((task) => task.state === 'running').length ?? 0,
  );
}

/** Asked before going back in a conversation: what runs in its background would stop. */
export function RewindQuestion({
  tabId,
  isOpen,
  onOpenChange,
  onConfirm,
}: {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  onConfirm: () => void;
}) {
  const { t } = useTranslation();
  const count = useRunningTasks(tabId);
  const provider = useTabProvider(tabId);
  const body = hasProgramEach(provider)
    ? t('chat.branch.rewindBody', { count, name: providerName(provider) })
    : t('chat.branch.rewindStops', { count });
  return (
    <ConfirmDialog
      isOpen={isOpen}
      title={t('chat.branch.rewindTitle')}
      body={body}
      confirmLabel={t('chat.branch.rewindConfirm')}
      isDanger
      onOpenChange={onOpenChange}
      onConfirm={onConfirm}
    />
  );
}
