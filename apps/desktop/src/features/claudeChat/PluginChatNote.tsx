import { Puzzle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { quotedIn, usePluginNames } from '@/features/plugins/pluginNames';
import { useChatStore } from './chatStore';
import styles from './PluginChatNote.module.css';
import { isTakenOver, useTabPlugin } from './pluginChat';

/**
 * Atop a conversation a plugin opened: whose it is, and that Claude here only reads this folder
 * and talks, whoever writes to it. Nothing for any other conversation.
 */
export function PluginChatNote({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const plugin = useTabPlugin(tabId);
  const nameOf = usePluginNames();
  const isYours = useChatStore((store) => isTakenOver(store.chats[tabId]?.items ?? []));
  if (!plugin) return null;
  const title = t('chat.plugin.opened', {
    name: quotedIn(t('chat.plugin.opened', { name: '' }), nameOf(plugin)),
  });
  return (
    <aside className={styles.note} aria-label={title}>
      <span className={styles.mark} aria-hidden="true">
        <Puzzle size={14} strokeWidth={1.75} />
      </span>
      <p className={styles.title}>{title}</p>
      <p className={styles.text}>{t('chat.plugin.openedNote')}</p>
      {isYours && <p className={styles.text}>{t('chat.plugin.yours')}</p>}
    </aside>
  );
}
