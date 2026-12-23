import { MessageCircle, SquareTerminal } from 'lucide-react';
import './chatTheme.css';
import { useEffect, useRef } from 'react';
import { Radio, RadioGroup, SelectionIndicator } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useShownChat } from '@/features/terminal/shownChat';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { classNames } from '@/ui/classNames';
import { Tooltip } from '@/ui/Tooltip';
import styles from './ChatPaneSwitch.module.css';
import { showChatPane } from './chatActions';
import type { ChatPane } from './chatModel';
import { useChatStore } from './chatStore';
import { isShown } from './kit/isShown';

/** The keys that flip between the two views, written the macOS way. */
export const PANE_SWITCH_KEYS = '⌃`';

/**
 * Whether the switch answers the keys: on screen, and not in a part of the page that is out of
 * reach (a view on its way out, or what lies under a modal).
 */
function isAtHand(element: Element | null): boolean {
  return element !== null && isShown(element) && element.closest('[inert]') === null;
}

/**
 * 對話｜終端機: two views of the same running conversation, the chosen one on a raised thumb that
 * glides over from the other. Ctrl+` flips them while the switch is at hand.
 */
export function PaneSwitch({
  value,
  onChange,
  className,
  labelClassName,
}: {
  value: ChatPane;
  onChange: (pane: ChatPane) => void;
  className?: string;
  /** On each view's name, for a place that lets the names go when it is narrow. */
  labelClassName?: string;
}) {
  const { t } = useTranslation();
  const group = useRef<HTMLDivElement>(null);
  const latest = useRef({ value, onChange });
  latest.current = { value, onChange };

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
      if (event.code !== 'Backquote' || !isAtHand(group.current)) return;
      event.preventDefault();
      event.stopPropagation();
      const { value: shown, onChange: change } = latest.current;
      change(shown === 'chat' ? 'terminal' : 'chat');
    };
    window.addEventListener('keydown', onKeyDown, { capture: true });
    return () => window.removeEventListener('keydown', onKeyDown, { capture: true });
  }, []);

  const label = classNames(styles.label, labelClassName);
  return (
    <RadioGroup
      ref={group}
      className={classNames(styles.switch, className)}
      aria-label={t('chat.paneLabel')}
      orientation="horizontal"
      value={value}
      onChange={(next) => onChange(next as ChatPane)}
    >
      <Tooltip content={t('chat.paneChat')} shortcut={PANE_SWITCH_KEYS}>
        <Radio value="chat" aria-label={t('chat.paneChat')} className={styles.segment}>
          <SelectionIndicator className={styles.thumb} isSelected={value === 'chat'} />
          <MessageCircle aria-hidden="true" />
          <span className={label}>{t('chat.paneChat')}</span>
        </Radio>
      </Tooltip>
      <Tooltip content={t('chat.paneTerminal')} shortcut={PANE_SWITCH_KEYS}>
        <Radio value="terminal" aria-label={t('chat.paneTerminal')} className={styles.segment}>
          <SelectionIndicator className={styles.thumb} isSelected={value === 'terminal'} />
          <SquareTerminal aria-hidden="true" />
          <span className={label}>{t('chat.paneTerminal')}</span>
        </Radio>
      </Tooltip>
    </RadioGroup>
  );
}

/** Chat or terminal for one tab, once its chat is up, and as long as it is there to read. */
export function ChatPaneSwitch({ tabId }: { tabId: string }) {
  const phase = useChatStore((state) => state.chats[tabId]?.phase);
  const pane = useChatStore((state) => state.chats[tabId]?.pane);
  const { isOver, isShown } = useShownChat(useTerminalStore((state) => state.tabs[tabId] ?? null));
  if (pane === undefined || !(phase === 'active' || isOver || isShown)) return null;
  return <PaneSwitch value={pane} onChange={(next) => showChatPane(tabId, next)} />;
}
