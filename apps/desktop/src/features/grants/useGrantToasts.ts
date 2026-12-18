import { useNavigate } from '@tanstack/react-router';
import { useTranslation } from 'react-i18next';
import { useDaemonEvents } from '@/ipc/DaemonProvider';
import { useFormat } from '@/lib/useFormat';
import { showToast } from '@/ui/Toast';
import { endedTitle, lastedOf, reasonText } from './grantText';

/**
 * Says that a session is over, and why, as its bar or its question goes away. After one that took
 * place, its record is a press away.
 */
export function useGrantToasts(): void {
  const { t } = useTranslation();
  const format = useFormat();
  const navigate = useNavigate();
  useDaemonEvents((event) => {
    const ended = event.event === 'plugin.grantsChanged' ? event.data.ended : undefined;
    const title = ended && endedTitle(ended, t);
    if (!ended || !title) return;
    const lasted = lastedOf(ended);
    const parts = [
      // The button said it already.
      ended.reason === 'byPerson' ? null : reasonText(ended, t),
      lasted === null ? null : t('grants.ended.lasted', { time: format.duration(lasted) }),
    ];
    showToast({
      title,
      description: parts.filter((part) => part !== null).join(' · ') || undefined,
      tone:
        ended.reason === 'failed' ? 'error' : ended.reason === 'byPerson' ? 'success' : 'neutral',
      // Signed out, the window shows no pages.
      action:
        lasted === null || ended.reason === 'signedOut'
          ? undefined
          : {
              label: t('grants.ended.view'),
              onAction: () =>
                void navigate({ to: '/settings/$section', params: { section: 'grants' } }),
            },
    });
  });
}
