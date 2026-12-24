// Whether a phone goes on with a conversation that went to Claude Desktop: the background service
// runs it then in a host made for the phone, and the tab's own host still says where it went.
import { useCallback, useEffect, useRef, useState } from 'react';
import { runsConversation } from '@/features/claudeChat/viewer/daemonJoin';
import { isMadeForPhone } from '@/features/terminal/phoneHandBack';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import type { DaemonEvent } from '@/ipc/types';
import { notePhone } from './phoneSince';

/** A phone's host may leave this conversation for another one, and a tab may take the host up. */
function isAbout(event: DaemonEvent, session: string): boolean {
  if (event.event === 'chatHost.changed') {
    return isMadeForPhone(event.data.record) || event.data.chat?.session === session.toLowerCase();
  }
  return event.event === 'chatHost.removed' || event.event === 'snapshot';
}

export function useIsOnPhone(session: string | null): boolean {
  const client = useDaemon();
  const [isOnPhone, setOnPhone] = useState(false);
  const attempt = useRef(0);

  const look = useCallback(() => {
    if (session === null) return;
    attempt.current += 1;
    const mine = attempt.current;
    // Every account's: the phone may go on with it in another one that shares its folder.
    client
      .call('chatHost.list', {})
      .then((hosts) => {
        if (mine !== attempt.current) return;
        const isThere = hosts.some(
          (host) => isMadeForPhone(host.record) && runsConversation(host, session),
        );
        if (isThere) notePhone(session);
        setOnPhone(isThere);
      })
      // A background service that can't say keeps what was known; the next snapshot asks again.
      .catch(() => {});
  }, [client, session]);

  useEffect(() => {
    look();
    return () => {
      attempt.current += 1;
    };
  }, [look]);

  useDaemonEvents((event) => {
    if (session !== null && isAbout(event, session)) look();
  });

  return isOnPhone;
}
