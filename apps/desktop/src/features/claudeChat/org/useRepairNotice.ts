import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { showToast } from '@/ui/Toast';
import { useChatStore } from '../chatStore';
import { claimRepairNotice, rearmRepairNotice } from './orgNoticeStore';

/** Says once per session that the plugin's folder in Linux had been changed and was put back. */
export function useRepairNotice(tabId: string): void {
  const { t } = useTranslation();
  const isRepaired = useChatStore((state) => state.chats[tabId]?.org.marketplace === 'repaired');
  useEffect(() => {
    if (!isRepaired) {
      rearmRepairNotice(tabId);
      return;
    }
    if (claimRepairNotice(tabId)) showToast({ title: t('chat.org.repaired'), tone: 'warn' });
  }, [isRepaired, tabId, t]);
}
