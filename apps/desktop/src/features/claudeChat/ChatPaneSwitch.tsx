import { MessageCircle, SquareTerminal } from 'lucide-react';
import './chatTheme.css';
import { useEffect, useRef } from 'react';
import { Radio, RadioGroup, SelectionIndicator } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Tooltip } from '@/ui/Tooltip';
import { showChatPane } from './bridgeSession';
import styles from './ChatPaneSwitch.module.css';
import { useChatStore } from './chatStore';
import { isShown } from './kit/isShown';

/** The keys that flip between the two views, written the macOS way. */
export const PANE_SWITCH_KEYS = '⌃`';

/** Chat or terminal for one tab: two views of the same running session. Ctrl+` flips them. */
export function ChatPaneSwitch({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const phase = useChatStore((state) => state.chats[tabId]?.phase);
  const pane = useChatStore((state) => state.chats[tabId]?.pane);
  const isActive = phase === 'active' && pane !== undefined;
  const group = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!isActive) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
      if (event.code !== 'Backquote' || !isShown(group.current)) return;
      event.preventDefault();
      event.stopPropagation();
      showChatPane(tabId, pane === 'chat' ? 'terminal' : 'chat');
    };
    window.addEventListener('keydown', onKeyDown, { capture: true });
    return () => window.removeEventListener('keydown', onKeyDown, { capture: true });
  }, [isActive, pane, tabId]);

  if (!isActive) return null;
  return (
    <RadioGroup
      ref={group}
      className={styles.switch}
      aria-label={t('chat.paneLabel')}
      orientation="horizontal"
      value={pane}
      onChange={(next) => showChatPane(tabId, next as 'chat' | 'terminal')}
    >
      <Tooltip content={t('chat.paneChat')} shortcut={PANE_SWITCH_KEYS}>
        <Radio value="chat" aria-label={t('chat.paneChat')} className={styles.segment}>
          <SelectionIndicator className={styles.thumb} isSelected={pane === 'chat'} />
          <MessageCircle aria-hidden="true" />
          <span className={styles.label}>{t('chat.paneChat')}</span>
        </Radio>
      </Tooltip>
      <Tooltip content={t('chat.paneTerminal')} shortcut={PANE_SWITCH_KEYS}>
        <Radio value="terminal" aria-label={t('chat.paneTerminal')} className={styles.segment}>
          <SelectionIndicator className={styles.thumb} isSelected={pane === 'terminal'} />
          <SquareTerminal aria-hidden="true" />
          <span className={styles.label}>{t('chat.paneTerminal')}</span>
        </Radio>
      </Tooltip>
    </RadioGroup>
  );
}
