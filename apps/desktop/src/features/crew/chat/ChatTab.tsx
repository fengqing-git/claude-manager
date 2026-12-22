import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useUiPreferences } from '@/app/uiPreferences';
import { CrewCallsProvider } from '@/features/claudeChat/crew/crewCalls';
import { PluginPanelTabs } from '@/features/plugins/frame/PluginPanelTabs';
import { useCrewGoals, useCrewOpenTasks } from '@/ipc/crewQueries';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { BoardRail } from '../board/BoardRail';
import { PanelTabs } from '../board/PanelTabs';
import { ThreadView } from '../board/ThreadView';
import { useBoardSide } from '../board/useBoardSide';
import { GoalStage } from '../motion/GoalStage';
import { PanelStage } from '../motion/PanelStage';
import { placeOf, rememberPlace } from '../placeMemory';
import { useTray } from '../rail/inbox/useTray';
import { keptScope, type RailScope, TaskRail } from '../rail/TaskRail';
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
import { useGoalNews } from './goalNews';
import { NewGoal } from './NewGoal';
import { GoalsToggle, TasksToggle } from './SideToggles';
import { useTrayNews } from './trayNews';
import { useOpenTask } from './useOpenTask';
import { useSides } from './useSides';
import { WaitingBanner } from './WaitingBanner';

/**
 * 對話: the goals down the left, the conversation with 駕駛員 in the middle, and on the right the
 * tasks or the goal's board (「任務｜討論」), or one task or thread opened at the side with 駕駛員
 * still in view. ⌘-click or 放大 opens a task in the middle, the list beside it. The person can hide
 * either side; the right one still comes out for a task opened there, and goes with it. A narrow
 * window keeps the conversation and opens the two sides over it on request.
 */
export function ChatTab({
  project,
  goal: wanted,
  task: openTask,
  thread: wantedThread,
  isTaskInMiddle,
  onSettings,
}: {
  project: CrewProject;
  goal: string | undefined;
  task: string | undefined;
  /** A thread of the board, at the side. */
  thread: string | undefined;
  isTaskInMiddle: boolean;
  onSettings: () => void;
}) {
  const { t } = useTranslation();
  const goalsId = useId();
  const panelId = useId();
  const tasksPanel = useId();
  const boardPanel = useId();
  const go = useCrewNav();
  const { data: allGoals, isPending, error, refetch } = useCrewGoals(project.id);
  const readTask = useOpenTask(project, openTask, wanted !== undefined);
  // Hidden but for what is open in it, the panel keeps that while the next task is read.
  const { crewPanelCollapsed } = useUiPreferences();
  const isReading = openTask !== undefined && readTask === undefined && !isTaskInMiddle;
  const now = { task: readTask, openThread: wantedThread };
  const kept = useRef(now);
  if (!isReading || !crewPanelCollapsed) kept.current = now;
  const { task, openThread } = kept.current;
  const isAtSide = task !== undefined && !isTaskInMiddle;
  const isThreadAtSide = openThread !== undefined && !isAtSide;
  const inPanel = isAtSide ? `task-${task.id}` : isThreadAtSide ? `thread-${openThread}` : null;
  const lastAtSide = useRef<string | null>(null);
  if (isAtSide) lastAtSide.current = task.id;

  const chat = useRef<HTMLDivElement>(null);
  const leavePanel = useCallback(() => go({ task: undefined, thread: undefined }), [go]);
  const sides = useSides(project.id, chat, inPanel, leavePanel);
  const { states, open } = sides;
  const columns = useChatColumns(chat, sides);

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
  const news = useGoalNews({
    project: project.id,
    goals: allGoals && goals,
    isHandedIn,
    // A task in the middle covers its conversation.
    open: isTaskInMiddle ? undefined : shownGoal,
  });

  const pick = (id: string) => {
    sides.settle();
    go({ goal: id, task: isTaskInMiddle ? undefined : openTask, thread: undefined });
  };
  const openAt = useCallback(
    (id: string, at: 'side' | 'middle') =>
      go({ task: id, at: at === 'middle' ? 'middle' : undefined, tab: 'chat' }),
    [go],
  );
  // Everything of the project that waits for the person, the tray's entries.
  const tray = useTray(project.id);
  const elsewhere = tray.entries.filter(
    (entry) => (entry.kind === 'task' ? entry.task.id : entry.item.task) !== task?.id,
  ).length;
  const trayNews = useTrayNews({
    project: project.id,
    entries: tray.entries,
    isRead: tray.isRead && openTasks !== undefined,
    isSideOut: states.panel === 'column' || open === 'panel',
    openTask: isTaskInMiddle ? openTask : undefined,
  });
  const board = useBoardSide({
    project,
    goal,
    thread: isThreadAtSide ? openThread : undefined,
    scopedGoal: scope === 'goal' && goal ? goal.id : null,
    aside: tray.aside,
  });
  const openThreadAt = (id: string) => go({ thread: id, tab: 'chat' });
  const panels = { tasks: tasksPanel, board: boardPanel };
  const tabPanel = (tab: 'tasks' | 'board') => ({ id: panels[tab], tab: `${panels[tab]}-tab` });
  const tabs = (tasksShown: number | null) => (
    <PanelTabs
      tab={board.tab}
      panels={panels}
      tasks={tasksShown}
      forYou={board.forYou}
      isBoardOff={!goal}
      onTab={board.choose}
    />
  );

  const rail = (
    <TaskRail
      project={project}
      goal={goal}
      scope={scope}
      onScope={(next) => {
        setScope(next);
        rememberPlace(project.id, { scope: next === 'all' ? 'all' : undefined });
      }}
      tabs={tabs}
      panel={tabPanel('tasks')}
      openTask={isTaskInMiddle ? openTask : undefined}
      revealTask={isTaskInMiddle ? openTask : (lastAtSide.current ?? undefined)}
      isDrawer={states.panel === 'drawer'}
      onOpen={openAt}
      onClose={sides.close}
    />
  );
  const list =
    board.tab === 'board' && goal ? (
      <BoardRail
        key={goal.id}
        project={project}
        goal={goal}
        tabs={tabs(board.taskCount)}
        panel={tabPanel('board')}
        label={t('crew.board.label')}
        openThread={board.lastThread ?? undefined}
        isDrawer={states.panel === 'drawer'}
        onOpen={openThreadAt}
        onClose={sides.close}
      />
    ) : (
      rail
    );
  const view = (one: CrewTask, at: 'side' | 'middle') => (
    <TaskView
      key={one.id}
      project={project}
      goal={goals.find((each) => each.id === one.goal)}
      task={one}
      at={at}
      isAlone={sides.isPeek}
      onBack={() => {
        if (at === 'side') sides.back();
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
        data-side={open ?? undefined}
        data-mode={sides.mode}
        data-goals={states.goals === 'column' ? undefined : states.goals}
        data-panel={states.panel === 'column' ? undefined : states.panel}
        data-resizing={columns.resizing ?? undefined}
        onKeyDown={(event) => {
          if (event.key !== 'Escape' || event.defaultPrevented) return;
          const isInPanel = sides.boxes.panel.current?.contains(event.target as Node) === true;
          const isTyping = (event.target as HTMLElement).matches('textarea, input');
          if (open !== null) {
            event.stopPropagation();
            sides.close();
          } else if (inPanel !== null && isInPanel && !isTyping) {
            event.stopPropagation();
            leavePanel();
          }
        }}
      >
        <div
          ref={sides.boxes.goals}
          className={styles.goalsSide}
          id={goalsId}
          tabIndex={open === 'goals' ? -1 : undefined}
          hidden={states.goals === 'hidden'}
          data-returns={sides.returns.goals || undefined}
          data-crew-glass={open === 'goals' || undefined}
        >
          <GoalList
            goals={goals}
            yours={yourTasks}
            unseen={news.unseen}
            isHandedIn={isHandedIn}
            isLoading={isPending}
            current={goal?.id ?? null}
            onPick={pick}
            onNew={() => pick('new')}
          />
          {columns.edge('goals', goalsId)}
        </div>
        <div className={styles.middle}>
          <GoalsToggle sides={sides} controls={goalsId} signal={news.signal} />
          <TasksToggle
            sides={sides}
            controls={panelId}
            needsYou={tray.entries.length}
            news={trayNews}
          />
          <GoalStage
            stageKey={stageKey}
            order={stageKey === 'loading' ? null : goalOrder(stageKey, goals, isHandedIn)}
          >
            {middle}
          </GoalStage>
        </div>
        {open !== null && (
          <div className={styles.scrim} aria-hidden="true" onPointerDown={sides.close} />
        )}
        <div
          ref={sides.boxes.panel}
          className={styles.panelSide}
          id={panelId}
          tabIndex={open === 'panel' ? -1 : undefined}
          hidden={states.panel === 'hidden'}
          data-returns={sides.returns.panel || undefined}
          data-peek={sides.isPeek || undefined}
          data-crew-glass={open === 'panel' || undefined}
        >
          {columns.edge('panel', panelId)}
          <PluginPanelTabs>
            <WaitingBanner count={inPanel === null ? 0 : elsewhere} onShow={sides.showList} />
            <PanelStage
              stageKey={inPanel ?? board.tab}
              depth={inPanel === null ? 0 : 1}
              isShown={states.panel === 'column' || open === 'panel'}
              focusOn={(panel) =>
                isAtSide
                  ? panel.querySelector<HTMLElement>('[data-task-title]')
                  : isThreadAtSide
                    ? panel.querySelector<HTMLElement>('[data-thread-title]')
                    : board.tab === 'board'
                      ? panel.querySelector<HTMLElement>(`[data-thread-open="${board.lastThread}"]`)
                      : panel.querySelector<HTMLElement>(`[data-task-open="${lastAtSide.current}"]`)
              }
            >
              {isAtSide ? (
                view(task, 'side')
              ) : isThreadAtSide ? (
                <ThreadView
                  key={openThread}
                  project={project}
                  goal={goal}
                  thread={openThread}
                  backTo={sides.isPeek ? null : t('crew.board.tab')}
                  onBack={sides.back}
                  onOpenTask={(id) => openAt(id, 'side')}
                />
              ) : (
                list
              )}
            </PanelStage>
          </PluginPanelTabs>
        </div>
      </div>
    </CrewCallsProvider>
  );
}
