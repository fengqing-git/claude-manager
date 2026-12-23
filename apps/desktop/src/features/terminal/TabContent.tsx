import { X } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isSettingUp } from '@/features/accounts/accountStatus';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { isCopyRestrictedError } from '@/features/accounts/copyRestriction';
import { ChatView } from '@/features/claudeChat/ChatView';
import { reopenAfterFailure } from '@/features/claudeChat/chatStart';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { InUseDialog } from '@/features/claudeChat/history/InUseDialog';
import { hostEndedOf } from '@/features/claudeChat/hostSeam';
import { endedSession } from '@/features/claudeChat/ownSession';
import { useRecordRefusal } from '@/features/claudeChat/recovery/goneRecords';
import { RecordAway } from '@/features/claudeChat/recovery/RecordAway';
import { RecordGone } from '@/features/claudeChat/recovery/RecordGone';
import { EndedPast } from '@/features/claudeChat/stopped/EndedPast';
import { StoppedBar } from '@/features/claudeChat/stopped/StoppedBar';
import { TerminalChatBar } from '@/features/claudeChat/TerminalChatBar';
import { useChatCurtain, WORKTREE_CURTAIN_MS } from '@/features/claudeChat/useChatCurtain';
import { useMarkSeen } from '@/features/claudeChat/useMarkSeen';
import { useGoneToDesktop } from '@/features/continueInDesktop/goneToDesktop';
import { HandedOverState } from '@/features/continueInDesktop/HandedOverState';
import { moveKey, useMoves } from '@/features/continueInDesktop/moves';
import { useTakeBack } from '@/features/continueInDesktop/useTakeBack';
import { EnginePanel } from '@/features/engines/EnginePanel';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { actionsFor } from '@/features/errors/errorActions';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { PhoneTerminalBar } from '@/features/phoneRemote/PhoneTerminalBar';
import { useTabHost } from '@/features/phoneRemote/phonesAtTerminal';
import { TerminalFitBanner } from '@/features/phoneRemote/TerminalFitBanner';
import { BootChecklist } from '@/features/workspace/BootChecklist';
import { SetupChecklist } from '@/features/workspace/SetupChecklist';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import type { ChatHostWait, ClaudeEngine, InstanceStatus, InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Spinner } from '@/ui/Spinner';
import { reopenChatTab } from './chatTabReopen';
import { useIsClaudeComing } from './claudeComing';
import { useHostRecovery } from './hostRecovery';
import { useEngineRefusal } from './hostRefusal';
import { isBrowsingConversations } from './listFocus';
import { useShownChat } from './shownChat';
import { useStartWait } from './startWait';
import styles from './TabContent.module.css';
import { TabStatusBar } from './TabStatusBar';
import { TerminalView } from './TerminalView';
import { closeTabByPerson as closeTab, openTerminalTab } from './tabActions';
import { useTerminalCover } from './terminalCover';
import { fitTerminal, focusTerminal, reconnectTerminal } from './terminalRegistry';
import { type TerminalTab, useTerminalStore } from './terminalStore';
import { useCopyFromLinux } from './useCopyFromLinux';

const WAITS_FOR = {
  conversations_moving: 'terminal.waitsFor.moving',
  conversations_not_mounted: 'terminal.waitsFor.notMounted',
} as const satisfies Record<ChatHostWait, string>;

/** What covers a tab until its session opens: the boot, Claude Code's install, or a spinner. */
export function waitingFor(
  tab: Pick<TerminalTab, 'kind' | 'phase'>,
  status: InstanceStatus,
): 'boot' | 'setup' | 'connecting' | null {
  if (tab.phase !== 'connecting' && tab.phase !== 'starting') return null;
  if (status.state.kind === 'starting') return 'boot';
  // Claude tabs wait for Claude Code's first-time install; shells open right away.
  if (tab.kind === 'claude' && status.state.kind === 'running' && isSettingUp(status.setup)) {
    return 'setup';
  }
  return 'connecting';
}

/** One tab's area: the terminal, plus startup progress or what ended it. */
export function TabContent({ tab, view }: { tab: TerminalTab; view: InstanceView }) {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  const copyFromLinux = useCopyFromLinux();
  const openWebLink = useOpenWebLink();
  const imageError = useErrorToast();
  const pane = useChatStore((state) => state.chats[tab.id]?.pane);
  const chatPhase = useChatStore((state) => state.chats[tab.id]?.phase);
  const recovery = useHostRecovery(tab.id);
  const hostId = useTabHost(tab.id);
  const refusal = useEngineRefusal(tab);
  const recordRefusal = useRecordRefusal(tab);
  const startWait = useStartWait(tab.id);
  const { isOver, isShown: showsChat, isUnread } = useShownChat(tab);
  const isCurtainDown = useChatCurtain(chatPhase, tab.worktree ? WORKTREE_CURTAIN_MS : undefined);
  const isClaudeComing = useIsClaudeComing(tab.id);
  const isChatStarting = chatPhase === 'starting' || chatPhase === 'waiting';
  // Past the curtain's time too, while there is no program whose screen could say anything.
  const isChatComing = isCurtainDown || (isClaudeComing && isChatStarting);
  // Reopened, the tab finds the worktree its first session made: it only opens it again.
  const hasMadeWorktree = useChatStore((state) => state.chats[tab.id]?.hasAnnouncedWorktree);
  const [isWorktreeMade, setIsWorktreeMade] = useState(hasMadeWorktree === true);
  if (hasMadeWorktree === true && !isWorktreeMade) setIsWorktreeMade(true);
  // Until the plugin says hello, a tab that makes its worktree says so; an existing one only opens.
  // A tab the background service held is being attached again instead. What its `claude` waits
  // for comes before any of them, once that takes long.
  const connecting = startWait
    ? t(WAITS_FOR[startWait])
    : tab.held?.kind === 'attaching'
      ? t('terminal.held.attaching')
      : tab.worktree && !tab.worktree.isExisting && !isWorktreeMade
        ? t('chat.worktree.row.creating')
        : t('terminal.connecting');
  const area = useRef<HTMLDivElement>(null);
  useMarkSeen(tab.id, area);
  useTerminalCover(tab.id, showsChat);
  useEffect(() => {
    if (pane === 'terminal') {
      fitTerminal(tab.id);
      if (!isBrowsingConversations()) focusTerminal(tab.id);
    }
  }, [pane, tab.id]);
  const targetOf = () => ({
    client,
    instance: view.instance.id,
    appVersion: host.appVersion,
    openLink: (url: string) => openWebLink(url, view.instance.id),
    copyText: (text: string) => void host.copyText(text),
    copyFromLinux,
    imageError,
  });
  const reopen = async (takesOver = false) => {
    engineBefore.current = null;
    const target = targetOf();
    const program = { kind: tab.kind, cwd: tab.cwd };
    if (tab.chat) await reopenChatTab(tab, target, program, takesOver);
    else reconnectTerminal(tab.id, target, program);
  };
  const back = useTakeBack(view, tab, reopen);
  // Another engine is the tab's once it starts with it: until then the person may be asked.
  const engineBefore = useRef<Pick<TerminalTab, 'engine'> | null>(null);
  const startWith = (engine: ClaudeEngine) => {
    engineBefore.current ??= { engine: tab.engine };
    useTerminalStore.getState().updateTab(tab.id, { engine });
    back.request();
  };
  const keepEngine = useCallback(() => {
    const before = engineBefore.current;
    engineBefore.current = null;
    if (before) useTerminalStore.getState().updateTab(tab.id, before);
  }, [tab.id]);
  // Off the screen before it started, it does not start.
  useEffect(() => keepEngine, [keepEngine]);
  const isGone = useGoneToDesktop(tab);
  const ended = endedSession(tab);
  const isHanding = useMoves(
    (state) =>
      ended !== null && state.moves[moveKey(view.instance.id, ended)]?.step.kind === 'handing',
  );
  const inUse = (
    <InUseDialog
      places={back.places}
      onFork={() => {
        back.fork(engineBefore.current ? tab.engine : undefined);
        keepEngine();
      }}
      onTakeOver={back.takeOver}
      onDismiss={() => {
        back.dismiss();
        keepEngine();
      }}
    />
  );

  if (isGone || isHanding) {
    return (
      <>
        <HandedOverState
          view={view}
          tab={tab}
          isHanding={isHanding}
          isChecking={back.isBusy}
          onContinue={back.request}
          onClose={() => closeTab(tab.id)}
        />
        {inUse}
      </>
    );
  }

  if (refusal) {
    return (
      <>
        <EnginePanel
          view={view}
          choice={tab.engine}
          error={refusal}
          onReady={back.request}
          onUse={startWith}
        />
        {inUse}
      </>
    );
  }

  if (recordRefusal) {
    const Panel = recordRefusal === 'gone' ? RecordGone : RecordAway;
    return (
      <>
        <Panel
          tabId={tab.id}
          isRetrying={back.isBusy}
          onRetry={back.request}
          onClose={() => closeTab(tab.id)}
        />
        {inUse}
      </>
    );
  }

  if (tab.phase === 'failed' && tab.error) {
    return (
      <div className={styles.failure}>
        <ErrorNotice
          error={tab.error}
          instanceId={view.instance.id}
          title={t('terminal.failedTitle')}
          retry={back.request}
          sandboxOnly
        />
        <div className={styles.failureActions}>
          {/* A copy the company keeps stopped here would only fail again. */}
          {!actionsFor(tab.error.code).includes('retry') && !isCopyRestrictedError(tab.error) && (
            <Button size="small" isPending={back.isBusy} onPress={back.request}>
              {t('common.retry')}
            </Button>
          )}
          <Button size="small" variant="plain" icon={<X />} onPress={() => closeTab(tab.id)}>
            {t('terminal.closeTab')}
          </Button>
        </div>
        {inUse}
      </div>
    );
  }

  const end = {
    tab,
    chatEnded: tab.chat ? hostEndedOf(tab.id) : null,
    recovery: tab.chat ? recovery : null,
    isChecking: back.isBusy,
    onReopen: back.request,
    onClose: () => closeTab(tab.id),
  };
  const waiting = waitingFor(tab, view.status);
  // The conversation goes on in a new `claude`: the old one's screen is covered until it shows.
  const isRelaunching = tab.held?.kind === 'relaunching' && !showsChat && !isChatComing && !waiting;
  const isOverlaid = waiting !== null || isChatComing || isRelaunching;
  return (
    <div ref={area} className={styles.content}>
      {tab.chat && !showsChat && tab.phase !== 'exited' && (
        // Over the terminal, never taking room from it: a new size would redraw it. Read and
        // reached before it, as it shows. The chat says which phones are at the terminal in the
        // tab's bar instead (PhoneTerminalChip).
        <div className={styles.bars}>
          <TerminalFitBanner host={hostId} terminal={tab.id} />
          <PhoneTerminalBar host={hostId} />
          <TerminalChatBar
            tabId={tab.id}
            onReopen={() => void reopenAfterFailure(tab.id, targetOf())}
          />
        </div>
      )}
      {/* Hidden, not removed: the terminal keeps its size and screen, one click away. */}
      <div
        className={styles.terminalLayer}
        data-covered={showsChat || undefined}
        data-overlaid={isOverlaid || undefined}
      >
        <TerminalView tab={tab} view={view} />
      </div>
      {showsChat && (
        <ChatView
          tabId={tab.id}
          folder={tab.title}
          stopped={isOver ? <StoppedBar {...end} /> : null}
        />
      )}
      {isChatComing && !waiting && (
        <div className={styles.overlay}>
          <div className={styles.connecting} role="status">
            <Spinner />
            <span>{connecting}</span>
          </div>
        </div>
      )}
      {isRelaunching && (
        <div className={styles.overlay}>
          <div className={styles.connecting} role="status">
            <Spinner />
            <span>{t('terminal.held.relaunching')}</span>
          </div>
        </div>
      )}
      {waiting && (
        <div className={styles.overlay}>
          {waiting === 'boot' ? (
            <BootChecklist view={view} />
          ) : waiting === 'setup' ? (
            <SetupChecklist
              view={view}
              onOpenShell={() => openTerminalTab(view.instance.slot, 'shell', tab.cwd)}
            />
          ) : (
            <div className={styles.connecting} role="status">
              <Spinner />
              <span>{connecting}</span>
            </div>
          )}
        </div>
      )}
      {tab.phase === 'exited' && !showsChat && (
        <TabStatusBar {...end} note={isUnread ? <EndedPast tabId={tab.id} /> : null} />
      )}
      {inUse}
    </div>
  );
}
