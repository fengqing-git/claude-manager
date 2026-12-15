import { ListChecks, ListTree, X } from 'lucide-react';
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { CrewCallsProvider } from '@/features/claudeChat/crew/crewCalls';
import { PluginPanelTabs } from '@/features/plugins/frame/PluginPanelTabs';
import { useCrewGoals, useCrewOpenTasks, useCrewTask } from '@/ipc/crewQueries';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { IconButton } from '@/ui/IconButton';
import { Tooltip } from '@/ui/Tooltip';
import { markSeen } from '../attention/seenStore';
import { GoalStage } from '../motion/GoalStage';
import { PanelStage } from '../motion/PanelStage';
import { placeOf, rememberPlace } from '../placeMemory';
import { useTray } from '../rail/inbox/useTray';
import { keptScope, type RailScope, TaskRail } from '../rail/TaskRail';
import { noteRecent } from '../recentTasks';
import { TaskView } from '../task/TaskView';
import { LoadProblem } from '../ui/LoadProblem';
import { useCrewNav } from '../useCrewNav';
import styles from './ChatTab.module.css';
import conversation from './Conversation.module.css';
import { ConversationSkeleton } from './ConversationSkeleton';
import { useChatColumns } from './chatColumns';
import { GoalConversation } from './GoalConversation';
import { GoalList } from './GoalList';
import { goalOrder, shownGoals, yourTasksByGoal } from './goalGroups';
import { NewGoal } from './NewGoal';
import { takeListRequest } from './showList';
import { useNarrow } from './useNarrow';
import { WaitingBanner } from './WaitingBanner';

/** The task the address names, wherever it is known, and what the page does on meeting it. */
function useOpenTask(project: CrewProject, id: string | undefined, hasGoal: boolean) {
  const go = useCrewNav();
  const { data: open } = useCrewOpenTasks(project.id);
  const { data: detail, isError } = useCrewTask(id ?? null);
  const task = open?.find((each) => each.id === id) ?? detail?.task;
  const shown = id && task?.id === id ? task : undefined;
  // A link to another project's task moves the page there; one that names no goal opens its own.
  const owner = shown?.project;
  const goal = shown?.goal;
  useEffect(() => {
    if (owner && owner !== project.id) go({ project: owner, goal });
    else if (goal && !hasGoal) go({ goal });
  }, [owner, goal, hasGoal, project.id, go]);
  // Gone for good: the list again.
  useEffect(() => {
    if (id && isError && !shown) go({ task: undefined });
  }, [id, isError, shown, go]);
  useEffect(() => {
    if (shown) {
      markSeen(shown);
      noteRecent(shown.project, shown.id);
    }
  }, [shown]);
  return shown;
}

/**
 * 對話: the goals down the left, the conversation with 駕駛員 in the middle, and on the right the
 * tasks, or one of them opened at the side with 駕駛員 still in view. ⌘-click or 放大 opens a task
 * in the middle, the list beside it. A narrow window keeps the conversation and opens the two
 * sides over it on request.
 */
export function ChatTab({
  project,
  goal: wanted,
  task: openTask,
  isTaskInMiddle,
  onSettings,
}: {
  project: CrewProject;
  goal: string | undefined;
  task: string | undefined;
  isTaskInMiddle: boolean;
  onSettings: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const goalsId = useId();
  const panelId = useId();
  const go = useCrewNav();
  const { data: allGoals, isPending, error, refetch } = useCrewGoals(project.id);
  const task = useOpenTask(project, openTask, wanted !== undefined);
  const isAtSide = task !== undefined && !isTaskInMiddle;
  const mode = isAtSide ? 'task' : 'list';
  const lastAtSide = useRef<string | null>(null);
  if (isAtSide) lastAtSide.current = task.id;

  const chat = useRef<HTMLDivElement>(null);
  const sides = { goals: useRef<HTMLDivElement>(null), panel: useRef<HTMLDivElement>(null) };
  const toggles = {
    goals: useRef<HTMLButtonElement>(null),
    panel: useRef<HTMLButtonElement>(null),
  };
  const { isGoalsDrawer, isPanelDrawer } = useNarrow(chat, mode);
  const columns = useChatColumns(chat, sides, mode);

  const [asked, setAsked] = useState<'goals' | 'panel' | null>(null);
  useEffect(() => {
    if (takeListRequest()) setAsked('panel');
  }, []);
  // A side that fits again is no drawer; a task at the side opens the drawer by itself.
  const side =
    isPanelDrawer && isAtSide
      ? 'panel'
      : asked === 'goals' && isGoalsDrawer
        ? 'goals'
        : asked === 'panel' && isPanelDrawer
          ? 'panel'
          : null;
  const closeSide = useCallback(() => {
    setAsked(null);
    if (isAtSide) go({ task: undefined });
  }, [isAtSide, go]);
  // A side opened over the conversation takes the keyboard; closed, it gives it back.
  const opened = useRef<'goals' | 'panel' | null>(null);
  const opener = useRef<Element | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the refs are stable.
  useEffect(() => {
    const before = opened.current;
    opened.current = side;
    if (side && side !== before) {
      opener.current = document.activeElement;
      const box = sides[side].current;
      if (!box?.contains(document.activeElement)) box?.focus({ preventScroll: true });
    } else if (before && !side) {
      const active = document.activeElement;
      const isLost = active === null || active === document.body;
      if (isLost || sides[before].current?.contains(active)) {
        const back = opener.current;
        const isThere = back instanceof HTMLElement && back.isConnected && back !== document.body;
        (isThere ? back : toggles[before].current)?.focus({ preventScroll: true });
      }
    }
  }, [side]);

  const [scope, setScope] = useState<RailScope>(() => keptScope(project.id));
  const goals = useMemo(() => shownGoals(allGoals), [allGoals]);
  const { data: openTasks } = useCrewOpenTasks(project.id);
  const yourTasks = useMemo(() => yourTasksByGoal(openTasks ?? []), [openTasks]);
  const isHandedIn = project.handIn !== undefined;
  const isShown = (id: string | undefined) => id === 'new' || goals.some((one) => one.id === id);
  const remembered = placeOf(project.id)?.goal;
  const named = wanted ?? (isShown(remembered) ? remembered : undefined);
  const picked = (isShown(named) ? named : undefined) ?? goals[0]?.id ?? 'new';
  const goal = goals.find((one) => one.id === picked);
  const shownGoal = goal?.id;
  useEffect(() => {
    if (shownGoal) rememberPlace(project.id, { goal: shownGoal });
  }, [project.id, shownGoal]);

  const pick = (id: string) => {
    setAsked(null);
    go({ goal: id, task: isTaskInMiddle ? undefined : openTask });
  };
  const openAt = useCallback(
    (id: string, at: 'side' | 'middle') =>
      go({ task: id, at: at === 'middle' ? 'middle' : undefined, tab: 'chat' }),
    [go],
  );
  // Everything of the project that waits for the person, the tray's entries.
  const tray = useTray(project.id);
  const needsYou = tray.entries.length;
  const elsewhere = tray.entries.filter(
    (entry) => (entry.kind === 'task' ? entry.task.id : entry.item.task) !== task?.id,
  ).length;
  const panelLabel =
    needsYou > 0 ? t('crew.rail.showWithCount', { count: needsYou }) : t('crew.rail.show');
  const backToList = () => {
    if (isPanelDrawer) setAsked('panel');
    go({ task: undefined });
  };

  const rail = (
    <TaskRail
      project={project}
      goal={goal}
      scope={scope}
      onScope={(next) => {
        setScope(next);
        rememberPlace(project.id, { scope: next === 'all' ? 'all' : undefined });
      }}
      openTask={isTaskInMiddle ? openTask : undefined}
      revealTask={isTaskInMiddle ? openTask : (lastAtSide.current ?? undefined)}
      isDrawer={isPanelDrawer}
      onOpen={openAt}
      onClose={closeSide}
    />
  );
  const view = (one: CrewTask, at: 'side' | 'middle') => (
    <TaskView
      key={one.id}
      project={project}
      goal={goals.find((each) => each.id === one.goal)}
      task={one}
      at={at}
      onBack={() => {
        if (at === 'side') backToList();
        else go({ task: undefined });
      }}
      onMove={(to) => openAt(one.id, to)}
      onOpen={(id) => openAt(id, at)}
    />
  );

  let middle: React.ReactNode;
  let stageKey: string;
  if (task && isTaskInMiddle) {
    stageKey = `task-${task.id}`;
    middle = view(task, 'middle');
  } else if (!allGoals && error) {
    stageKey = 'problem';
    middle = (
      <section className={conversation.panel} aria-label={t('crew.goals.loadFailed')}>
        <LoadProblem
          error={error}
          title={t('crew.goals.loadFailed')}
          onRetry={() => void refetch()}
        />
      </section>
    );
  } else if (isPending) {
    stageKey = 'loading';
    middle = <ConversationSkeleton />;
  } else if (goal) {
    stageKey = goal.id;
    middle = (
      <GoalConversation key={goal.id} project={project} goal={goal} onSettings={onSettings} />
    );
  } else {
    stageKey = 'new';
    // Asked for by name, the box takes the keyboard; as the empty project's default it does not.
    middle = <NewGoal project={project} takesFocus={wanted === 'new'} onSettings={onSettings} />;
  }

  return (
    <CrewCallsProvider project={project} onOpen={openAt}>
      {/* biome-ignore lint/a11y/noStaticElementInteractions: Escape closes a side opened over the conversation, or the task in the panel. */}
      <div
        ref={chat}
        className={styles.chat}
        style={columns.style}
        data-side={side ?? undefined}
        data-mode={mode}
        data-goals={isGoalsDrawer ? 'drawer' : undefined}
        data-panel={isPanelDrawer ? 'drawer' : undefined}
        data-resizing={columns.resizing ?? undefined}
        onKeyDown={(event) => {
          if (event.key !== 'Escape' || event.defaultPrevented) return;
          const isInPanel = sides.panel.current?.contains(event.target as Node) === true;
          const isTyping = (event.target as HTMLElement).matches('textarea, input');
          if (side !== null) {
            event.stopPropagation();
            closeSide();
          } else if (isAtSide && isInPanel && !isTyping) {
            event.stopPropagation();
            go({ task: undefined });
          }
        }}
      >
        <div
          ref={sides.goals}
          className={styles.goalsSide}
          id={goalsId}
          tabIndex={side === 'goals' ? -1 : undefined}
          data-crew-glass={side === 'goals' || undefined}
        >
          <GoalList
            goals={goals}
            yours={yourTasks}
            isHandedIn={isHandedIn}
            isLoading={isPending}
            current={goal?.id ?? null}
            onPick={pick}
            onNew={() => pick('new')}
          />
          {columns.edge('goals', goalsId)}
        </div>
        <div className={styles.middle}>
          {isGoalsDrawer && (
            <IconButton
              label={t('crew.goals.show')}
              icon={side === 'goals' ? <X /> : <ListTree />}
              size="small"
              ref={toggles.goals}
              className={styles.goalsToggle}
              aria-expanded={side === 'goals'}
              aria-controls={goalsId}
              onPress={() => setAsked(side === 'goals' ? null : 'goals')}
            />
          )}
          {isPanelDrawer && (
            <Tooltip content={panelLabel}>
              <Button
                ref={toggles.panel}
                className={styles.panelToggle}
                aria-label={panelLabel}
                aria-expanded={side === 'panel'}
                aria-controls={panelId}
                onPress={() => setAsked('panel')}
              >
                <ListChecks size={16} strokeWidth={1.9} aria-hidden="true" />
                {needsYou > 0 && side !== 'panel' && (
                  <span className={styles.badge} aria-hidden="true">
                    {format.number(needsYou)}
                  </span>
                )}
              </Button>
            </Tooltip>
          )}
          <GoalStage
            stageKey={stageKey}
            order={stageKey === 'loading' ? null : goalOrder(stageKey, goals, isHandedIn)}
          >
            {middle}
          </GoalStage>
        </div>
        {side !== null && (
          <div className={styles.scrim} aria-hidden="true" onPointerDown={closeSide} />
        )}
        <div
          ref={sides.panel}
          className={styles.panelSide}
          id={panelId}
          tabIndex={side === 'panel' ? -1 : undefined}
          data-crew-glass={side === 'panel' || undefined}
        >
          {columns.edge('panel', panelId)}
          <PluginPanelTabs>
            <WaitingBanner count={isAtSide ? elsewhere : 0} onShow={backToList} />
            <PanelStage
              stageKey={isAtSide ? `task-${task.id}` : 'list'}
              depth={isAtSide ? 1 : 0}
              isShown={!isPanelDrawer || side === 'panel'}
              focusOn={(panel) =>
                isAtSide
                  ? panel.querySelector<HTMLElement>('[data-task-title]')
                  : panel.querySelector<HTMLElement>(`[data-task-open="${lastAtSide.current}"]`)
              }
            >
              {isAtSide ? view(task, 'side') : rail}
            </PanelStage>
          </PluginPanelTabs>
        </div>
      </div>
    </CrewCallsProvider>
  );
}
