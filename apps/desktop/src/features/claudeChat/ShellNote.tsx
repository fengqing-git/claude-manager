import { useTranslation } from 'react-i18next';
import { showChatPane } from './chatActions';
import { useChatStore } from './chatStore';
import { ChatButton } from './kit/ChatButton';
import styles from './worktree/WorktreeNote.module.css';

/**
 * What Claude Code's own box would run in a shell; from here it goes as words (`typing.rs`). A
 * Chinese or Japanese keyboard types the wide `！`.
 */
const SHELL_COMMAND = /^\s*[!！]\s*[^\s!！]/;

/** Above the message box while it holds a `!` command: that it is not run from here. */
export function ShellNote({ tabId, text }: { tabId: string; text: string }) {
  const { t } = useTranslation();
  const isActive = useChatStore((state) => state.chats[tabId]?.phase === 'active');
  if (!SHELL_COMMAND.test(text)) return null;
  return (
    <div className={styles.note} role="status">
      <p className={styles.text}>{t('chat.shellNote', { mark: '!' })}</p>
      {isActive && (
        <ChatButton size="small" variant="ghost" onPress={() => showChatPane(tabId, 'terminal')}>
          {t('chat.mcp.openTerminal')}
        </ChatButton>
      )}
    </div>
  );
}
