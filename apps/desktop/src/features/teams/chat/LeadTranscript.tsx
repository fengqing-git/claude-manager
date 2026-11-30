import { type ReactNode, useCallback, useEffect, useMemo, useRef } from 'react';
import { TranscriptFrame } from '@/features/claudeChat/ChatTranscript';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { Markdown } from '@/features/claudeChat/Markdown';
import { StatusLine } from '@/features/claudeChat/StatusLine';
import { isReport } from '@/features/claudeChat/subSession/ReportRow';
import { isTaskBrief } from '@/features/claudeChat/subSession/taskBrief';
import { teamToolOf } from '@/features/claudeChat/team/teamTools';
import { useKeptRows } from '@/features/claudeChat/transcript/keptRows';
import type { Row } from '@/features/claudeChat/transcript/rows';
import { useMessageLinks } from '@/features/claudeChat/useMessageLinks';
import { showEarlier } from '@/features/claudeChat/viewer/daemonWatch';
import { useAppended } from '@/features/team/live/useAppended';
import { isNotifyMessage } from '@/features/team/notify/notifyMessage';
import { useHost } from '@/ipc/DaemonProvider';
import { useTeamJobs } from '@/ipc/queries';
import { useTeamActivity, useTeamSuggestions } from '@/ipc/teamsQueries';
import type { Team, TeamGoal } from '@/ipc/types';
import { SuggestionCard } from '../dispatch/SuggestionCard';
import { FlowLine } from '../integration/FlowLine';
import { goalJobs } from '../model/goals';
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
import { useLeadTerminalOpener } from './leadTerminalNav';
import { PlanCard } from './PlanCard';
import { OwnerBubble, SayHead } from './TalkRows';

const NO_ITEMS: readonly ChatItem[] = [];

/**
 * 監工's conversation as the chat keeps it, drawn the 對話 way: the person's words as bubbles on
 * the right, 監工's answers under its tile, each `create_tasks` call as the 派工計畫 flow, and a
 * line wherever 監工 or one of the goal's tasks changed hands. Tool calls, cards and streaming stay
 * the chat's own.
 */
export function LeadTranscript({
  chatKey,
  team,
  goal,
  label,
  header,
  isReadOnly = false,
}: {
  chatKey: string;
  team: Team;
  goal: TeamGoal;
  label: string;
  header?: ReactNode;
  /** Watched from elsewhere: what waits shows, but nothing in it can be taken back. */
  isReadOnly?: boolean;
}) {
  const items = useChatStore((state) => state.chats[chatKey]?.items ?? NO_ITEMS);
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
  const showTerminal = useLeadTerminalOpener(chatKey, goal.id);
  const hasEarlier = useChatStore(
    (state) => (state.viewers[chatKey]?.viewer.earlier ?? null) !== null,
  );
  const entries = useChatStore((state) => state.viewers[chatKey]?.viewer.entries);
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
  // Read only after it showed: it fades in where the placeholder stood instead of popping.
  const isLate = useRef(!isRead).current;
  const times = timesOf(entries);
  const { data: jobs } = useTeamJobs();
  const { data: activity } = useTeamActivity(team.id);
  const { data: suggestions } = useTeamSuggestions(team.id, team.dispatch !== undefined);
  const { openLink, openPath } = useMessageLinks(chatKey);
  const host = useHost();
  const copy = useCallback((text: string) => void host.copyText(text), [host]);
  const rows = useKeptRows(items);
  // Only this goal's tasks matter here: another task's change leaves the lines where they are.
  const goalJobIds = goalJobs(goal.id, jobs ?? [])
    .map((job) => job.id)
    .join(' ');
  const cards = useMemo(
    () => (suggestions ?? []).filter((card) => card.goal === goal.id),
    [suggestions, goal.id],
  );
  const events = useMemo(
    () =>
      leadEvents(
        goal.leadChanges,
        activity?.entries,
        new Set(goalJobIds.split(' ')),
        cards,
        goal.id,
      ),
    [goal.leadChanges, activity?.entries, goalJobIds, cards, goal.id],
  );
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
      if (isLeadEventRow(row)) {
        if (row.event.kind === 'flow') return <FlowLine entry={row.event.entry} isNew={isNew} />;
        return row.event.kind === 'suggestion' ? (
          <SuggestionCard card={row.event.card} team={team} isNew={isNew} />
        ) : (
          <EventLine event={row.event} team={team} isNew={isNew} />
        );
      }
      if (isSayHeadRow(row)) {
        return <SayHead chatKey={chatKey} team={team} goal={goal} head={row} isNew={isNew} />;
      }
      if (
        row.kind === 'user' &&
        !isReport(row.text) &&
        !isNotifyMessage(row.text) &&
        !isTaskBrief(row.text)
      ) {
        return <OwnerBubble tabId={chatKey} item={row} onCopy={copy} isNew={isNew} />;
      }
      if (row.kind === 'assistant') {
        return (
          <div className={styles.say} data-item-id={row.id} data-arrived={isNew || undefined}>
            <Markdown text={row.text} onLink={openLink} onPath={openPath} onCopy={copy} />
          </div>
        );
      }
      if (row.kind === 'teamTask' && teamToolOf(row.tool.tool) === 'create_tasks') {
        return <PlanCard tool={row.tool} team={team} isNew={isNew} />;
      }
      return undefined;
    },
    [team, goal, chatKey, copy, openLink, openPath],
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
      <LeadQueue chatKey={chatKey} goal={goal.id} isReadOnly={isReadOnly} />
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
        onShowTerminal={showTerminal}
        renderRow={renderRow}
        hasEarlier={hasEarlier}
        onEarlier={hasEarlier ? () => showEarlier(chatKey) : undefined}
        label={label}
        header={header}
        footer={footer}
      />
    </div>
  );
}
