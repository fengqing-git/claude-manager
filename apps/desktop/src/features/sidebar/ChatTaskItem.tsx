import { Bot, ChevronRight, Layers, Radar, SquareTerminal, Workflow } from 'lucide-react';
import type { CSSProperties, ReactNode } from 'react';
import { Button, TreeItem, TreeItemContent } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { ToolChild } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { BackgroundTask, TaskKind } from '@/features/claudeChat/tasks/taskModel';
import { latestStep } from '@/features/claudeChat/tasks/taskNesting';
import { useTaskRun } from '@/features/claudeChat/tasks/useTaskRun';
import { TASK_KIND_KEYS } from '@/features/claudeChat/tasks/useTaskWords';
import { useToldTask } from '@/features/claudeChat/tasks/useToldTask';
import { toolTitle } from '@/features/claudeChat/toolActivity';
import { isQuietTool } from '@/features/claudeChat/toolSummary';
import {
  contentStart,
  guidePath,
  linesWidth,
  ROW_GEOMETRY,
  type RowGuides,
} from '@/features/terminal/treeGuides';
import type { Color, DesktopRunningTask, InstanceId } from '@/ipc/types';
import styles from './ChatTaskItem.module.css';
import type { ChatTaskView } from './chatTaskRows';
import { Marked } from './RowParts';
import rowStyles from './SidebarRow.module.css';
import type { ChatTaskNode, ChatTasksMoreNode } from './sidebarTree';
import { useDaemonTask } from './useDaemonRunningTasks';
import { useTaskClock } from './useTaskClock';

const KIND_ICONS = {
  agent: Bot,
  shell: SquareTerminal,
  monitor: Radar,
  workflow: Workflow,
  other: Layers,
} as const satisfies Record<TaskKind, unknown>;

const KINDS: readonly TaskKind[] = ['agent', 'shell', 'monitor', 'workflow', 'other'];

function viewOfTab(task: BackgroundTask): ChatTaskView {
  return {
    kind: task.kind,
    title: task.title,
    detail: task.detail,
    model: task.model,
    effort: task.effort,
    startedAt: task.startedAt,
  };
}

function viewOfDaemon(task: DesktopRunningTask): ChatTaskView {
  const started = task.startedAt ? Date.parse(task.startedAt) : Number.NaN;
  return {
    kind: KINDS.find((kind) => kind === task.kind) ?? 'other',
    title: task.title,
    detail: task.detail,
    model: task.model ?? null,
    effort: task.effort ?? null,
    startedAt: Number.isFinite(started) ? started : null,
  };
}

function stepOfDaemon(task: DesktopRunningTask): ToolChild | null {
  const step = task.latestStep;
  if (!step || isQuietTool(step.tool)) return null;
  return {
    id: step.id,
    tool: step.tool,
    input: step.input,
    state: step.state === 'running' ? 'running' : step.state === 'error' ? 'error' : 'done',
    output: '',
  };
}

/** The task as it is now, read where it lives, so that its steps redraw this row alone. */
function useLiveTask(
  account: InstanceId,
  node: ChatTaskNode,
): { view: ChatTaskView; latest: ToolChild | null } | null {
  const { source, task } = node;
  const tab = source.kind === 'tab' ? source.tab : null;
  const inTab = useChatStore((state) =>
    tab === null ? null : (state.chats[tab]?.tasks.find((each) => each.id === task.id) ?? null),
  );
  const ofTab = useToldTask(tab, inTab);
  const ofDaemon = useDaemonTask(
    account,
    source.kind === 'daemon' ? source.session : null,
    task.id,
  );
  if (ofTab) {
    return {
      view: viewOfTab(ofTab),
      latest: ofTab.kind === 'agent' ? latestStep(ofTab) : null,
    };
  }
  if (ofDaemon) return { view: viewOfDaemon(ofDaemon), latest: stepOfDaemon(ofDaemon) };
  return null;
}

/** How long it has run, short: 「25s」, 「4m」, 「1h 5m」. */
function useElapsed(startedAt: number | null): string | null {
  const { t } = useTranslation();
  const now = useTaskClock();
  if (startedAt === null) return null;
  const seconds = Math.max(0, Math.floor((now - startedAt) / 1000));
  if (seconds < 60) return t('sidebar.chatTask.seconds', { count: seconds - (seconds % 5) });
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return t('sidebar.chatTask.minutes', { count: minutes });
  return t('sidebar.chatTask.hours', { hours: Math.floor(minutes / 60), minutes: minutes % 60 });
}

function Lines({ guides }: { guides?: RowGuides }) {
  const lines = guides ? guidePath(guides) : '';
  if (!lines) return null;
  const width = linesWidth(guides?.column ?? 2);
  return (
    <svg
      className={rowStyles.lines}
      width={width}
      height={ROW_GEOMETRY.height + 1}
      viewBox={`0 -1 ${width} ${ROW_GEOMETRY.height + 1}`}
      aria-hidden="true"
      focusable="false"
    >
      <path d={lines} />
    </svg>
  );
}

function rowStyle(color: Color, guides: RowGuides | undefined, stagger: number): CSSProperties {
  return {
    '--hue': `var(--hue-${color})`,
    '--inset': `${contentStart(guides?.column ?? 2)}px`,
    '--stagger': stagger,
  } as CSSProperties;
}

/**
 * A subagent or background task the conversation above runs, while it runs: what it is, its
 * name and, quieter, what it does now, then the model it runs on and how long it has run. The
 * time moves every few seconds and nothing on the row moves on its own. Choosing it shows the
 * task in the conversation's tasks panel; one a subagent started hangs under that subagent.
 */
export function ChatTaskItem({
  node,
  account,
  color,
  guides,
  stagger,
  query,
  isOpen,
  children,
}: {
  node: ChatTaskNode;
  account: InstanceId;
  color: Color;
  guides?: RowGuides;
  stagger: number;
  query: string;
  /** It shows the tasks under it. */
  isOpen: boolean;
  children?: ReactNode;
}) {
  const { t } = useTranslation();
  const live = useLiveTask(account, node);
  const view = live?.view ?? null;
  const runOf = useTaskRun(node.source.kind === 'tab' ? node.source.tab : '');
  const run = view ? runOf(view) : null;
  const elapsed = useElapsed(view?.startedAt ?? node.task.startedAt);
  const kind = view?.kind ?? 'other';
  const Icon = KIND_ICONS[kind];
  const title = view?.title || view?.detail || node.task.title || t('chat.tasks.untitled');
  const doing = live?.latest ? toolTitle(live.latest, live.latest.state === 'running', t) : null;
  const kindWord = t(TASK_KIND_KEYS[kind]);
  const facts = [
    t('sidebar.chatTask.label', { kind: kindWord, title }),
    view?.detail && view.detail !== title ? view.detail : null,
    run?.full ?? null,
    elapsed ? t('sidebar.chatTask.running', { elapsed }) : null,
    doing ? t('sidebar.chatTask.doing', { step: doing }) : null,
    node.parentTitle ? t('chat.tasks.startedBy', { title: node.parentTitle }) : null,
  ].filter((fact): fact is string => Boolean(fact));
  const hasChildren = children !== undefined;
  return (
    <TreeItem
      id={node.key}
      textValue={title}
      className={`${rowStyles.row} ${styles.chatTask}`}
      data-key={node.key}
      data-kind={kind}
      data-open={(hasChildren && isOpen) || undefined}
      aria-label={facts.join(t('common.listSeparator'))}
      style={rowStyle(color, guides, stagger)}
      onContextMenu={(event) => event.preventDefault()}
    >
      <TreeItemContent>
        <Lines guides={guides} />
        <span className={styles.icon} aria-hidden="true">
          <Icon />
        </span>
        <span className={styles.words} title={facts.join('\n')} aria-hidden="true">
          <span className={styles.title}>
            <Marked text={title} query={query} />
          </span>
          {doing && <span className={styles.doing}>{doing}</span>}
        </span>
        {run && (
          <span className={styles.model} aria-hidden="true">
            {run.model}
          </span>
        )}
        {elapsed && (
          <span className={styles.elapsed} aria-hidden="true">
            {elapsed}
          </span>
        )}
        {hasChildren && (
          <Button slot="chevron" className={rowStyles.chevron}>
            <ChevronRight className={rowStyles.turn} aria-hidden="true" />
          </Button>
        )}
      </TreeItemContent>
      {children}
    </TreeItem>
  );
}

/** The rest of a conversation's running tasks, counted; choosing it opens its tasks panel. */
export function ChatTasksMoreItem({
  node,
  color,
  guides,
  stagger,
}: {
  node: ChatTasksMoreNode;
  color: Color;
  guides?: RowGuides;
  stagger: number;
}) {
  const { t } = useTranslation();
  const text = t('sidebar.chatTask.more', { count: node.count });
  return (
    <TreeItem
      id={node.key}
      textValue={text}
      className={`${rowStyles.row} ${styles.chatTask} ${styles.more}`}
      data-key={node.key}
      aria-label={t('sidebar.chatTask.moreLabel', { count: node.count })}
      style={rowStyle(color, guides, stagger)}
      onContextMenu={(event) => event.preventDefault()}
    >
      <TreeItemContent>
        <Lines guides={guides} />
        <span className={styles.icon} aria-hidden="true">
          <Layers />
        </span>
        <span className={styles.words} aria-hidden="true">
          <span className={styles.doing}>{text}</span>
        </span>
      </TreeItemContent>
    </TreeItem>
  );
}
