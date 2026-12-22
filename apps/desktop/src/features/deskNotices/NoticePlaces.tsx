import { useNavigate } from '@tanstack/react-router';
import { useEffect, useState } from 'react';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import type { NoticePlace } from '@/ipc/client';
import { useHost } from '@/ipc/DaemonProvider';
import { AccountPlace } from './AccountPlace';
import { ChatPlace } from './ChatPlace';
import { PluginPlace } from './PluginPlace';
import { useOnce } from './useOnce';

type PlainPlace = Exclude<NoticePlace, { kind: 'chat' | 'account' | 'plugin' }>;

/** A place its address says all of. */
function PagePlace({ place }: { place: PlainPlace }) {
  const navigate = useNavigate();
  useOnce(() => {
    switch (place.kind) {
      case 'goal': {
        const { project, goal, task } = place;
        void navigate({ to: '/team', search: { project, tab: 'chat', goal, task } });
        return;
      }
      case 'crew':
        void navigate({ to: '/team', search: { project: place.project, tab: 'chat' } });
        return;
      case 'lineup':
        void navigate({ to: '/team', search: { tab: 'lineup' } });
        return;
      case 'notificationSettings':
        void navigate({ to: '/settings/$section', params: { section: 'notifications' } });
        return;
      case 'app':
        // The shell brought the window to the front already.
        return;
    }
  });
  return null;
}

function AskedPlace() {
  const host = useHost();
  const [asked, setAsked] = useState<{ id: number; place: NoticePlace } | null>(null);
  useEffect(() => {
    const take = () => {
      host.takeNoticePlace().then(
        // Taken, the shell has it no more: it counts even when this effect is over by then.
        (place) => {
          if (place) setAsked((last) => ({ id: (last?.id ?? 0) + 1, place }));
        },
        () => {},
      );
    };
    const stop = host.onNoticeOpen(take);
    take();
    return stop;
  }, [host]);
  if (!asked) return null;
  const { id, place } = asked;
  switch (place.kind) {
    case 'chat':
      return <ChatPlace key={id} chat={place.chat} />;
    case 'account':
      return <AccountPlace key={id} instance={place.instance} />;
    case 'plugin':
      return <PluginPlace key={id} plugin={place.plugin} page={place.page} />;
    default:
      return <PagePlace key={id} place={place} />;
  }
}

/**
 * Goes where the person asked to from the notice window. Mounted once, in the main window behind
 * its gate: what was asked before signing in waits in the shell until then. Not in a linked
 * window, which shows another computer.
 */
export function NoticePlaces() {
  return useLinkedWindow() === null ? <AskedPlace /> : null;
}
