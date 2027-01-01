import { Square } from 'lucide-react';
import { useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { stopTurn } from '../chatActions';
import { isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import { ChatButton } from '../kit/ChatButton';
import { ChatTooltip } from '../kit/ChatTooltip';
import { DotsSpinner } from '../kit/DotsSpinner';
import { stopsBackground } from '../provider';
import { ReadOnlyContext } from '../stopped/readOnly';
import { useTabProvider } from '../tabProvider';

/** The engine tries for this long, and tells nobody when it comes to nothing. */
const GIVES_UP_MS = 20_000;

interface StopAllProps {
  tabId: string;
  /** It goes with the last of them, or as a turn begins: whoever was on it goes on from here. */
  onFocusLost: () => void;
}

/**
 * Stops all that goes on with no turn running, of an agent that has no stop for one thing alone.
 * While a turn runs, the stop at the message box does the same, and this is not there.
 */
export function StopAll(props: StopAllProps) {
  const isReadOnly = useContext(ReadOnlyContext);
  const provider = useTabProvider(props.tabId);
  const isBetweenTurns = useChatStore((state) => {
    const chat = state.chats[props.tabId];
    return chat?.phase === 'active' && !isBusy(chat);
  });
  if (isReadOnly || !isBetweenTurns || !stopsBackground(provider)) return null;
  return <StopAllButton {...props} />;
}

function StopAllButton({ tabId, onFocusLost }: StopAllProps) {
  const { t } = useTranslation();
  const button = useRef<HTMLButtonElement>(null);
  const focusLost = useRef(onFocusLost);
  const [isStopping, setIsStopping] = useState(false);
  focusLost.current = onFocusLost;

  useEffect(() => {
    if (!isStopping) return;
    const timer = window.setTimeout(() => setIsStopping(false), GIVES_UP_MS);
    return () => window.clearTimeout(timer);
  }, [isStopping]);

  useLayoutEffect(
    () => () => {
      if (button.current === document.activeElement) focusLost.current();
    },
    [],
  );

  return (
    <ChatTooltip content={t('agy.chat.task.stopAll')} description={t('agy.chat.task.stopAllHint')}>
      <ChatButton
        ref={button}
        variant="ghost"
        size="small"
        isPending={isStopping}
        onPress={() => {
          setIsStopping(true);
          stopTurn(tabId);
        }}
      >
        {isStopping ? (
          <DotsSpinner isSmall />
        ) : (
          <Square size={9} fill="currentColor" strokeWidth={0} aria-hidden="true" />
        )}
        {t(isStopping ? 'chat.tasks.stopping' : 'agy.chat.task.stopAll')}
      </ChatButton>
    </ChatTooltip>
  );
}
