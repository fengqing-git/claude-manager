import { Play, Smartphone } from 'lucide-react';
import { useEffect, useRef, useSyncExternalStore } from 'react';
import { useTranslation } from 'react-i18next';
import { DesktopAppIcon } from '@/features/accounts/desktop/desktopIcon';
import { desktopStatusesOf } from '@/features/accounts/desktop/desktopStatuses';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { noteHostEnded, takeHostEnded } from '@/features/claudeChat/hosting/hostEnded';
import { endedSession } from '@/features/claudeChat/ownSession';
import { sendButtonOf } from '@/features/claudeChat/queue/sendButton';
import { useConversationLabel } from '@/features/terminal/conversationLabel';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import { useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor } from '@/ipc/desktopApp';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { Spinner } from '@/ui/Spinner';
import styles from './HandedOverState.module.css';
import { useWasOnPhone } from './phoneSince';
import { useContinueInDesktop } from './useContinueInDesktop';
import { useIsOnPhone } from './useIsOnPhone';
import { useIsSlow } from './useIsSlow';

export interface HandedOverStateProps {
  view: InstanceView;
  tab: TerminalTab;
  /** It ended here, and Claude Desktop has not answered yet. */
  isHanding: boolean;
  /** Where it is open is being looked up, before it is taken up here. */
  isChecking: boolean;
  onContinue: () => void;
  onClose: () => void;
}

/**
 * In place of a conversation that goes on in Claude Desktop, or on a phone since: where it is, the
 * way there, and taking it up here again. The suggested one is wherever the person can go on
 * right now.
 */
export function HandedOverState({ isHanding, ...props }: HandedOverStateProps) {
  const root = useRef<HTMLDivElement>(null);
  // What had the keyboard went away with the conversation: the next Tab goes on from here.
  useEffect(() => {
    if (document.activeElement === document.body) root.current?.focus({ preventScroll: true });
  }, []);
  return (
    <div ref={root} tabIndex={-1} className={styles.state}>
      {isHanding ? <OnItsWay /> : <InDesktop {...props} />}
    </div>
  );
}

function OnItsWay() {
  const { t } = useTranslation();
  const isSlow = useIsSlow(true);
  return (
    <EmptyState
      icon={<Spinner size="large" />}
      title={<span role="status">{t('continueInDesktop.handing')}</span>}
      description={isSlow ? t('continueInDesktop.slow') : undefined}
    />
  );
}

function InDesktop({
  view,
  tab,
  isChecking,
  onContinue,
  onClose,
}: Omit<HandedOverStateProps, 'isHanding'>) {
  const { t } = useTranslation();
  const { id } = view.instance;
  const desktop = useContinueInDesktop(view);
  const statuses = desktopStatusesOf(desktopAppFor(useHost()));
  const isRunning = useSyncExternalStore(
    statuses.subscribe,
    () => statuses.get(id)?.phase === 'running',
  );
  const session = endedSession(tab);
  const isOnPhone = useIsOnPhone(session);
  const wasOnPhone = useWasOnPhone(session) || isOnPhone;
  // A phone takes up only what Claude Desktop let go of: what runs there now is not this one.
  const isOpen = isRunning && !wasOnPhone;
  const queued = useChatStore((state) => state.chats[tab.id]?.waiting.length ?? 0);
  const button = useChatStore((state) => sendButtonOf(state.chats[tab.id]));
  const { title } = useConversationLabel(tab);
  // Taken up again in this tab, the conversation marks where it was in Claude Desktop.
  useEffect(() => noteHostEnded(tab.id, 'claude_desktop'), [tab.id]);
  // Where a phone went on since, a break to mark would not be Claude Desktop's.
  useEffect(() => {
    if (wasOnPhone) takeHostEnded(tab.id);
  }, [wasOnPhone, tab.id]);

  const go = desktop.isSupported && session && (
    <Button
      variant={isOpen ? 'primary' : 'secondary'}
      icon={<DesktopAppIcon />}
      isDisabled={desktop.blocked !== undefined}
      onPress={() => desktop.start(session, title)}
    >
      {t(isOpen ? 'continueInDesktop.tab.back' : 'continueInDesktop.tab.open')}
    </Button>
  );
  const stay = (
    <Button
      variant={isOpen ? 'secondary' : 'primary'}
      icon={<Play />}
      isPending={isChecking}
      onPress={onContinue}
    >
      {t('continueInDesktop.tab.here')}
    </Button>
  );
  const waiting = button
    ? t('continueInDesktop.tab.kept', { count: queued, button: t(`chat.queue.${button}`) })
    : t('continueInDesktop.tab.queued', { count: queued });
  // What waited went to the phone along with the conversation.
  const isWaitingHere = queued > 0 && !wasOnPhone;
  const phoneTitle = isOnPhone ? 'phoneTitle' : 'phoneOverTitle';
  const heading = wasOnPhone ? phoneTitle : isOpen ? 'title' : 'closedTitle';
  const phoneBody = isOnPhone ? 'body' : 'phoneOverBody';
  const body = wasOnPhone ? phoneBody : isOpen ? 'body' : 'closedBody';
  return (
    <EmptyState
      icon={wasOnPhone ? <Smartphone /> : <DesktopAppIcon />}
      title={t(`continueInDesktop.tab.${heading}`)}
      description={t(`continueInDesktop.tab.${body}`)}
      actions={
        <>
          {isOpen ? go : stay}
          {isOpen ? stay : go}
          <Button variant="plain" onPress={onClose}>
            {t('terminal.closeTab')}
          </Button>
        </>
      }
      footnote={isWaitingHere ? waiting : desktop.blocked}
    />
  );
}
