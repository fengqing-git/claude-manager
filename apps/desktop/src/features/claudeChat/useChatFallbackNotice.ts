import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { showToast } from '@/ui/Toast';
import { useChatStore } from './chatStore';
import { hasEngineFailed } from './viewer/engineFailure';

/** Says once why a tab that asked for the chat view shows the terminal instead. */
export function useChatFallbackNotice(tabId: string): void {
  const { t } = useTranslation();
  const reason = useChatStore((state) => state.chats[tabId]?.reason ?? null);
  const said = useRef<string | null>(null);
  useEffect(() => {
    if (!reason || said.current === reason) return;
    said.current = reason;
    // The daemon's engine failed: the bar over the terminal says so, with the way back.
    if (hasEngineFailed(tabId)) return;
    showToast({
      title: t('chat.fallbackTitle'),
      description: t(`chat.fallback.${reason}`),
      tone: 'warn',
    });
  }, [reason, t, tabId]);
}
