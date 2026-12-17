import { useEffect, useState } from 'react';
import { SessionBar, type SessionBarProps, type ShownSession } from './SessionBar';

/** How long after a 「斷開」 that did not get through the next one goes out. */
const RESEND_MS = 1_500;

export interface WindowSessionBarProps
  extends Pick<SessionBarProps, 'isTitleBar' | 'look' | 'className'> {
  grant: ShownSession | null;
  /** Whether the background service is there to hear 「斷開」, where the window knows. */
  isConnected?: boolean;
  onEnd: (id: string) => Promise<void>;
}

/**
 * The main window's bar in a window of its own, which hears of the session from the shell. What
 * fills the window, a plugin's page or an account's Linux, lies below it in an element of its
 * own: it can neither draw one like it here nor cover it. Once pressed, 「斷開」 is sent until it
 * gets through, as while the background service is away, or until the session is gone: there is
 * no place here to say more.
 */
export function WindowSessionBar({
  grant,
  isConnected = true,
  onEnd,
  ...look
}: WindowSessionBarProps) {
  const [ending, setEnding] = useState<string | null>(null);
  const isEnding = grant !== null && grant.id === ending;

  // biome-ignore lint/correctness/useExhaustiveDependencies: one press sends, however often this is drawn again.
  useEffect(() => {
    if (!isEnding || !isConnected) return;
    let isOver = false;
    let resend: ReturnType<typeof setTimeout> | undefined;
    const send = () => {
      onEnd(grant.id).catch(() => {
        if (!isOver) resend = setTimeout(send, RESEND_MS);
      });
    };
    send();
    return () => {
      isOver = true;
      clearTimeout(resend);
    };
  }, [isEnding, isConnected]);

  if (!grant) return null;
  return (
    <SessionBar {...look} grant={grant} isEnding={isEnding} onEnd={() => setEnding(grant.id)} />
  );
}
