import { useCallback, useEffect, useMemo, useRef } from 'react';
import { TranscriptFrame } from '@/features/claudeChat/ChatTranscript';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { lineupOfCall } from '@/features/claudeChat/crew/crewTools';
import { hasLeadNote } from '@/features/claudeChat/crew/leadNotes';
import { NewsRow } from '@/features/claudeChat/crew/NewsRow';
import { isNews } from '@/features/claudeChat/crew/news';
import { Markdown } from '@/features/claudeChat/Markdown';
import { StatusLine } from '@/features/claudeChat/StatusLine';
import { isReport } from '@/features/claudeChat/subSession/ReportRow';
import { isTaskBrief } from '@/features/claudeChat/subSession/taskBrief';
import { TasksWait } from '@/features/claudeChat/tasks/TasksWait';
import { useKeptRows } from '@/features/claudeChat/transcript/keptRows';
import { LeadNotes } from '@/features/claudeChat/transcript/RowView';
import type { Row } from '@/features/claudeChat/transcript/rows';
import { useMessageLinks } from '@/features/claudeChat/useMessageLinks';
import { showEarlier } from '@/features/claudeChat/viewer/daemonWatch';
import { useCrewLineups } from '@/ipc/crewQueries';
import { useHost } from '@/ipc/DaemonProvider';
import type { CrewGoal, CrewProject } from '@/ipc/types';
import { LineupCard } from '../lineupCard';
import { useAppended } from '../live/useAppended';
import { TranscriptSkeleton } from './ConversationSkeleton';
import { EventLine } from './EventLine';
import { timesOf } from './itemTimes';
import { LeadQueue } from './LeadQueue';
import styles from './LeadTranscript.module.css';
import {
  isLeadEventRow,
  isSayHeadRow,
  keepOwnRows,
  leadEvents,
  ownRowsOf,
  withLeadEvents,
  withSayHeads,
} from './leadRows';
import type { Placed } from './outbox';
import { OwnerBubble, SayHead } from './TalkRows';

const NO_ITEMS: readonly ChatItem[] = [];

/** How a watched conversation stands, as its transcript draws it. */
export function useChatRun(chatKey: string) {
  const isRunning = useChatStore((state) => state.chats[chatKey]?.isRunning === true);
  const turnStartedAt = useChatStore((state) => state.chats[chatKey]?.turnStartedAt ?? null);
  const tokens = useChatStore((state) => {
    const chat = state.chats[chatKey];
    return chat ? chat.turnTokens + Math.round(chat.streamChars / 4) : 0;
  });
  // A card here or a question in the terminal: either way the turn waits on the person.
  const isAwaiting = useChatStore((state) => {
    const chat = state.chats[chatKey];
    return (
      chat?.attention != null ||
      chat?.items.some((item) => item.kind === 'request' && item.state === 'pending') === true
    );
  });
  const hasEarlier = useChatStore(
    (state) => (state.viewers[chatKey]?.viewer.earlier ?? null) !== null,
  );
  // Read once a snapshot came (or what it holds shows already, or the conversation stopped).
  const isRead = useChatStore((state) => {
    const chat = state.chats[chatKey];
    const viewer = state.viewers[chatKey]?.viewer;
    return (
      (chat?.items.length ?? 0) > 0 ||
      (viewer !== undefined && (viewer.epoch !== null || viewer.end !== null)) ||
      chat?.phase === 'unavailable'
    );
  });
  return { isRunning, turnStartedAt, tokens, isAwaiting, hasEarlier, isRead };
}

/**
 * 駕駛員's conversation as the chat keeps it, drawn the 對話 way: the person's words as bubbles on
 * the right, 駕駛員's answers under its tile, its calls to the crew as quiet cards, and a line
 * wherever another account took the lead. Tool calls, cards and streaming stay the chat's own.
 */
export function LeadTranscript({
  chatKey,
  project,
  goal,
  said,
  label,
  onShowTerminal,
  onFocusBox,
}: {
  chatKey: string;
  project: CrewProject;
  goal: CrewGoal;
  /** What the person told 駕駛員 that is not read yet. */
  said: Placed;
  label: string;
  onShowTerminal: () => void;
  /** The keyboard goes back to 駕駛員's box. */
  onFocusBox: () => void;
}) {
  const items = useChatStore((state) => state.chats[chatKey]?.items ?? NO_ITEMS);
  const entries = useChatStore((state) => state.viewers[chatKey]?.viewer.entries);
  const { isRunning, turnStartedAt, tokens, isAwaiting, hasEarlier, isRead } = useChatRun(chatKey);
  // Read only after it showed: it fades in where the placeholder stood instead of popping.
  const isLate = useRef(!isRead).current;
  const times = timesOf(entries);
  const { data: lineups } = useCrewLineups(project.id);
  const { openLink, openPath } = useMessageLinks(chatKey);
  const host = useHost();
  const copy = useCallback((text: string) => void host.copyText(text), [host]);
  const rows = useKeptRows(items);
  // Every change of the goal's counts brings a new goal: only who leads matters to the rows.
  const leadKey = JSON.stringify([goal.lead, goal.leadChanges]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key is what they say.
  const led = useMemo(() => ({ lead: goal.lead, leadChanges: goal.leadChanges }), [leadKey]);
  const events = useMemo(() => leadEvents(led.leadChanges), [led]);
  // A chunk streamed in changes only the row it went into: the heads and lines made again for
  // it stay the objects they were, so the rows above are not drawn again.
  const keptOwn = useRef<ReadonlyMap<string, Row>>(new Map());
  const placed = useMemo(
    () =>
      keepOwnRows(
        withSayHeads(withLeadEvents(rows, events, (id) => times.get(id) ?? null)),
        keptOwn.current,
      ),
    [rows, events, times],
  );
  useEffect(() => {
    keptOwn.current = ownRowsOf(placed);
  }, [placed]);
  // Rows the conversation grows by come in gently; the rows are drawn by the chat's frame, so
  // they ask here by id. A ref, so a new answer does not draw every row again.
  const isAppended = useAppended(
    placed.map((row) => row.id),
    isRead,
  );
  const appended = useRef(isAppended);
  appended.current = isAppended;

  const renderRow = useCallback(
    (row: Row) => {
      const isNew = appended.current(row.id);
      if (isLeadEventRow(row)) return <EventLine event={row.event} isNew={isNew} />;
      if (isSayHeadRow(row)) {
        return <SayHead chatKey={chatKey} project={project} goal={led} head={row} isNew={isNew} />;
      }
      if (row.kind === 'user' && isNews(row.text)) {
        return <NewsRow id={row.id} text={row.text} isNew={isNew} />;
      }
      if (row.kind === 'user' && hasLeadNote(row.text)) {
        return (
          <LeadNotes row={row}>
            {(said) => <OwnerBubble tabId={chatKey} item={said} onCopy={copy} isNew={isNew} />}
          </LeadNotes>
        );
      }
      if (row.kind === 'user' && !isReport(row.text) && !isTaskBrief(row.text)) {
        return <OwnerBubble tabId={chatKey} item={row} onCopy={copy} isNew={isNew} />;
      }
      if (row.kind === 'assistant') {
        return (
          <div className={styles.say} data-item-id={row.id} data-arrived={isNew || undefined}>
            <Markdown text={row.text} onLink={openLink} onPath={openPath} onCopy={copy} />
          </div>
        );
      }
      if (row.kind === 'crewCard') {
        const id = lineupOfCall(row.tool);
        const lineup = id ? lineups?.find((each) => each.id === id) : undefined;
        if (lineup) {
          return (
            <div data-item-id={row.tool.id}>
              <LineupCard lineup={lineup} />
            </div>
          );
        }
      }
      return undefined;
    },
    [project, led, chatKey, copy, openLink, openPath, lineups],
  );

  // The turn's line and what waits to be sent are the person's own: they show while the
  // conversation is still being read, under its placeholder, where they will stand.
  const footer = (
    <>
      {isRunning && (
        <div className={styles.status}>
          <StatusLine
            startedAt={turnStartedAt}
            tokens={tokens}
            isAwaiting={isAwaiting}
            isHidden={false}
          />
        </div>
      )}
      <LeadQueue chatKey={chatKey} goal={{ id: goal.id, said }} onEmpty={onFocusBox} />
    </>
  );
  if (!isRead) {
    return (
      <div className={styles.lead}>
        <TranscriptSkeleton />
        <div className={styles.pendingFoot}>{footer}</div>
      </div>
    );
  }
  return (
    <div className={styles.lead} data-late={isLate || undefined}>
      <TranscriptFrame
        tabId={chatKey}
        rows={placed}
        isRunning={isRunning}
        isLive
        onShowTerminal={onShowTerminal}
        renderRow={renderRow}
        hasEarlier={hasEarlier}
        onEarlier={hasEarlier ? () => showEarlier(chatKey) : undefined}
        label={label}
        footer={
          <>
            {footer}
            <TasksWait tabId={chatKey} takesRoom />
          </>
        }
      />
    </div>
  );
}
