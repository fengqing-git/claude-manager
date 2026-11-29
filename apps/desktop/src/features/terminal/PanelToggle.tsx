import { PanelLeftClose, PanelLeftOpen } from 'lucide-react';
import { Button as AriaButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { tabActivityOf } from '@/features/claudeChat/tabActivity';
import { Tooltip } from '@/ui/Tooltip';
import styles from './PanelToggle.module.css';
import { useTerminalStore } from './terminalStore';

const TOGGLE_ATTRIBUTE = 'data-conversation-toggle';

/** Puts the keyboard on the toggle, as when the list it controls goes away under it. */
export function focusPanelToggle(): void {
  requestAnimationFrame(() =>
    document.querySelector<HTMLElement>(`[${TOGGLE_ATTRIBUTE}]`)?.focus(),
  );
}

type OthersSignal = 'waiting' | 'unseen';

/** What the other conversations of the account ask for most: an answer, or a look. */
function useOthersActivity(slot: number, active: string | null): OthersSignal | null {
  const ids = useTerminalStore(
    useShallow((state) => (state.order[slot] ?? []).filter((id) => id !== active)),
  );
  return useChatStore((state) => {
    const marks = ids.map((id) => tabActivityOf(state.chats[id]));
    if (marks.includes('waiting')) return 'waiting';
    return marks.includes('unseen') ? 'unseen' : null;
  });
}

export interface PanelToggleProps {
  slot: number;
  active: string | null;
  /** The list it shows and hides. */
  controls: string;
  isShown: boolean;
  onPress: () => void;
}

/**
 * Shows or hides the conversation list. While the list is hidden, a dot tells that another
 * conversation waits for an answer (amber) or finished unseen (accent).
 */
export function PanelToggle({ slot, active, controls, isShown, onPress }: PanelToggleProps) {
  const { t } = useTranslation();
  const others = useOthersActivity(slot, active);
  const signal = isShown ? null : others;
  const label = isShown ? t('tabs.hidePanel') : t('tabs.showPanel');
  const name = signal ? `${label}${t('common.listSeparator')}${t(`tabs.others.${signal}`)}` : label;
  return (
    <Tooltip content={label}>
      <AriaButton
        className={styles.toggle}
        aria-label={name}
        aria-expanded={isShown}
        aria-controls={isShown ? controls : undefined}
        onPress={onPress}
        {...{ [TOGGLE_ATTRIBUTE]: '' }}
      >
        {isShown ? <PanelLeftClose aria-hidden="true" /> : <PanelLeftOpen aria-hidden="true" />}
        {signal && <span className={styles.signal} data-activity={signal} aria-hidden="true" />}
      </AriaButton>
    </Tooltip>
  );
}
