import { memo, type ReactNode } from 'react';
import { CollaborationNote } from '@/features/team/notify/CollaborationNote';
import { NotifyCard } from '@/features/team/notify/NotifyCard';
import { isNotifyMessage } from '@/features/team/notify/notifyMessage';
import { MessageActions } from '../branch/MessageActions';
import { ChatImages } from '../ChatImages';
import styles from '../ChatTranscript.module.css';
import type { FileTarget } from '../fileLinks';
import { FindScopeContext } from '../find/findReveal';
import { Markdown } from '../Markdown';
import { SettledRequest } from '../PermissionCard';
import { isReport, ReportRow } from '../subSession/ReportRow';
import { SessionRecord } from '../subSession/SessionRecord';
import { TaskBriefCard } from '../subSession/TaskBriefCard';
import { isTaskBrief, parseTaskBrief } from '../subSession/taskBrief';
import { ThinkingRow } from '../ThinkingRow';
import { ToolGroup } from '../ToolGroup';
import { TaskLine } from '../tasks/TaskLine';
import { TaskResultRow } from '../tasks/TaskResultRow';
import { TeamSteps } from '../team/TeamSteps';
import { TeamTaskCard } from '../team/TeamTaskCard';
import { useTeamCards } from '../team/teamCardsScope';
import { WorktreeRow } from '../worktree/WorktreeRow';
import type { Row } from './rows';
import { CommandRow, NoticeRow } from './SystemRows';

/** A row drawn by another part of the view, named after the items it draws for find. */
function ItemFrame({ ids, children }: { ids: readonly string[]; children: ReactNode }) {
  return (
    <div className={styles.itemFrame} data-item-id={ids.join(' ')}>
      <FindScopeContext.Provider value={ids}>{children}</FindScopeContext.Provider>
    </div>
  );
}

export interface RowViewProps {
  tabId: string;
  row: Row;
  isStreaming: boolean;
  openLink: (url: string) => void;
  openPath: (target: FileTarget) => void;
  copy: (text: string) => void;
  onShowTerminal: () => void;
  /** The conversation's first message (`openingPromptId`): the only one drawn as a brief. */
  isOpening?: boolean;
}

/**
 * One row of the conversation. Its root names the items it draws (`data-item-id`) for find. Drawn
 * again only when its row or how it is drawn changes, not on every chunk the turn streams.
 */
export const RowView = memo(function RowView({
  tabId,
  row,
  isStreaming,
  openLink,
  openPath,
  copy,
  onShowTerminal,
  isOpening = false,
}: RowViewProps) {
  const teamCards = useTeamCards();
  switch (row.kind) {
    case 'user':
      // What sub-sessions reported back was not written by the person: no bubble of theirs.
      if (isReport(row.text)) {
        return (
          <ReportRow
            tabId={tabId}
            itemId={row.id}
            text={row.text}
            onLink={openLink}
            onPath={openPath}
          />
        );
      }
      // News of the conversation's tasks is the app's, as reports are; outside the 協作 page
      // it is only a record of what was said.
      if (isNotifyMessage(row.text) && !teamCards) {
        return (
          <ItemFrame ids={[row.id]}>
            <CollaborationNote text={row.text} />
          </ItemFrame>
        );
      }
      if (isNotifyMessage(row.text)) {
        return (
          <NotifyCard
            tabId={tabId}
            itemId={row.id}
            text={row.text}
            onLink={openLink}
            onPath={openPath}
          />
        );
      }
      // A sub-session's first message is the brief the app typed in for Claude.
      if (isOpening && isTaskBrief(row.text)) {
        const brief = parseTaskBrief(row.text);
        if (brief) {
          return (
            <TaskBriefCard
              tabId={tabId}
              itemId={row.id}
              text={row.text}
              promptRef={row.ref}
              brief={brief}
              onLink={openLink}
              onPath={openPath}
              onCopy={copy}
            />
          );
        }
      }
      // A message that waited for its turn arrives in the waiting look and settles into its own.
      return (
        <div
          className={styles.user}
          data-item-id={row.id}
          data-from-queue={row.fromQueue || undefined}
        >
          <ChatImages tabId={tabId} images={row.images} saved={row.savedImages} />
          {row.text && (
            <div className={styles.bubbleRow}>
              <div className={styles.bubble}>{row.text}</div>
            </div>
          )}
          <MessageActions
            tabId={tabId}
            text={row.text}
            target={{ kind: 'prompt', id: row.id, ref: row.ref }}
            className={styles.actions}
            onCopy={copy}
          />
        </div>
      );
    case 'assistant':
      return (
        <div className={styles.assistant} data-item-id={row.id}>
          <Markdown text={row.text} onLink={openLink} onPath={openPath} onCopy={copy} />
        </div>
      );
    case 'thinking':
      return <ThinkingRow itemId={row.id} text={row.text} isStreaming={isStreaming} />;
    case 'command':
      return <CommandRow item={row} onShowTerminal={onShowTerminal} />;
    case 'tools':
      return <ToolGroup entries={row.entries} tools={row.tools} />;
    case 'tasks':
      return (
        <ItemFrame ids={row.tools.map((tool) => tool.id)}>
          <TaskLine tabId={tabId} tools={row.tools} />
        </ItemFrame>
      );
    case 'teamTask':
      return (
        <ItemFrame ids={[row.tool.id]}>
          <TeamTaskCard tabId={tabId} tool={row.tool} />
        </ItemFrame>
      );
    case 'teamSteps':
      return <TeamSteps tabId={tabId} tools={row.tools} />;
    case 'tool':
    case 'turn_summary':
    case 'own':
      return null;
    case 'request':
      if (row.request === 'session') {
        return (
          <ItemFrame ids={[row.id]}>
            <SessionRecord tabId={tabId} item={row} />
          </ItemFrame>
        );
      }
      return (
        <ItemFrame ids={[row.id]}>
          <SettledRequest
            item={row}
            onLink={openLink}
            onPath={openPath}
            onShowTerminal={onShowTerminal}
          />
        </ItemFrame>
      );
    case 'notice':
      return <NoticeRow tabId={tabId} item={row} onShowTerminal={onShowTerminal} />;
    case 'worktree':
      return (
        <ItemFrame ids={[row.id]}>
          <WorktreeRow item={row} />
        </ItemFrame>
      );
    case 'task_result':
      // Its root names its item itself.
      return <TaskResultRow tabId={tabId} item={row} />;
  }
});
