import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { tabActivityOf } from '@/features/claudeChat/tabActivity';
import { useWaitsForSignIn } from './foldedActivity';
import { type PanelSignal, PanelSignalDot, PanelToggleButton } from './PanelToggleButton';
import { useTerminalStore } from './terminalStore';

const TOGGLE_ATTRIBUTE = 'data-conversation-toggle';

/** Puts the keyboard on the toggle, as when the list it controls goes away under it. */
export function focusPanelToggle(): void {
  requestAnimationFrame(() =>
    document.querySelector<HTMLElement>(`[${TOGGLE_ATTRIBUTE}]`)?.focus(),
  );
}

/** What the other conversations of the account ask for most: an answer or a sign-in, or a look. */
function useOthersActivity(slot: number, active: string | null): PanelSignal | null {
  const ids = useTerminalStore(
    useShallow((state) => (state.order[slot] ?? []).filter((id) => id !== active)),
  );
  const waitsForSignIn = useWaitsForSignIn(ids);
  return useChatStore((state) => {
    const marks = ids.map((id) => tabActivityOf(state.chats[id]));
    if (waitsForSignIn || marks.includes('waiting')) return 'waiting';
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
 * conversation waits for an answer or a sign-in (amber) or finished unseen (accent).
 */
export function PanelToggle({ slot, active, controls, isShown, onPress }: PanelToggleProps) {
  const { t } = useTranslation();
  const others = useOthersActivity(slot, active);
  const signal = isShown ? null : others;
  return (
    <PanelToggleButton
      side="start"
      label={isShown ? t('tabs.hidePanel') : t('tabs.showPanel')}
      note={signal ? t(`tabs.others.${signal}`) : undefined}
      controls={isShown ? controls : undefined}
      isShown={isShown}
      onPress={onPress}
      {...{ [TOGGLE_ATTRIBUTE]: '' }}
    >
      {signal && <PanelSignalDot signal={signal} />}
    </PanelToggleButton>
  );
}
