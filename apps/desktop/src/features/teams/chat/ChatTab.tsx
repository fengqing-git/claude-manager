import { ListTree, UsersRound, X } from 'lucide-react';
import { useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useTeamJobs } from '@/ipc/queries';
import { useTeamGoals } from '@/ipc/teamsQueries';
import type { Team } from '@/ipc/types';
import { IconButton } from '@/ui/IconButton';
import { LoadProblem } from '../LoadProblem';
import { shownGoals } from '../model/goals';
import { isAskingYou, isLegacy, jobsOfTeam } from '../model/teamJobs';
import { placeOf, rememberPlace } from '../placeMemory';
import { ScenePanel } from '../scene/ScenePanel';
import { useTeamsNav } from '../useTeamsNav';
import styles from './ChatTab.module.css';
import conversation from './Conversation.module.css';
import { ConversationSkeleton } from './ConversationSkeleton';
import { GoalConversation } from './GoalConversation';
import { GoalList } from './GoalList';
import { GoalStage } from './GoalStage';
import { GOAL_GROUPS, groupGoals } from './goalGroups';
import { LegacyRecords } from './LegacyRecords';
import { NewGoal } from './NewGoal';

/** Where the middle's content stands in the goals column, for the way it moves in. */
function stageOrder(
  key: string,
  goals: ReturnType<typeof shownGoals>,
  jobs: ReturnType<typeof jobsOfTeam>,
): number {
  if (key === 'new') return -1;
  if (key === 'legacy') return Number.MAX_SAFE_INTEGER;
  const groups = groupGoals(goals, jobs);
  return GOAL_GROUPS.flatMap((group) => groups[group]).findIndex((entry) => entry.goal.id === key);
}

/**
 * 對話 (v3): the goals down the left, the conversation with 監工 in the middle, and 現場, what
 * every role does now, down the right. A narrow window keeps the conversation and opens the two
 * sides over it on request.
 */
export function ChatTab({
  team,
  goal: wanted,
  conversation: session,
}: {
  team: Team;
  goal: string | undefined;
  /** The old page's link to the tasks of a conversation: the goal of that session. */
  conversation: string | undefined;
}) {
  const { t } = useTranslation();
  // Its own per copy: another team cross-fading in shows a second 對話 for a moment.
  const goalsId = useId();
  const sceneId = useId();
  const go = useTeamsNav();
  const { data: allGoals, isPending, error, refetch } = useTeamGoals(team.id);
  const { data: allJobs } = useTeamJobs();
  const [side, setSide] = useState<'goals' | 'scene' | null>(null);
  const goals = shownGoals(allGoals);
  const jobs = jobsOfTeam(allJobs, team.id);
  const legacy = jobs.filter(isLegacy);
  // An old link names the conversation that handed tasks out: the goal running it now, else the
  // goal its tasks belong to, once the goal moved to a new session.
  const fromSession = session
    ? (allGoals?.find((goal) => goal.session === session)?.id ??
      jobs.find((job) => job.conversation === session && job.place?.goal)?.place?.goal)
    : undefined;
  // An archived goal is out of the column and closed, whatever the address says.
  const isShown = (id: string | undefined) =>
    id === 'new' || id === 'legacy' || goals.some((one) => one.id === id);
  // An address that names no goal opens the one last shown on this team, while it is still here.
  const remembered = placeOf(team.id)?.goal;
  const named = wanted ?? fromSession ?? (isShown(remembered) ? remembered : undefined);
  const picked = (isShown(named) ? named : undefined) ?? goals[0]?.id ?? 'new';
  const goal = goals.find((one) => one.id === picked);
  const pick = (id: string) => {
    setSide(null);
    go({ goal: id, conversation: undefined });
  };
  const shownGoal = goal?.id;
  useEffect(() => {
    if (shownGoal) rememberPlace(team.id, { goal: shownGoal });
  }, [team.id, shownGoal]);

  let panel: React.ReactNode;
  if (!allGoals && error) {
    panel = (
      <section className={conversation.panel} aria-label={t('teams.goals.loadFailed')}>
        <LoadProblem
          error={error}
          title={t('teams.goals.loadFailed')}
          onRetry={() => void refetch()}
        />
      </section>
    );
  } else if (isPending) panel = <ConversationSkeleton />;
  else if (picked === 'legacy') {
    panel = <LegacyRecords jobs={legacy} onOpen={(job) => go({ job }, { push: true })} />;
  } else if (goal) panel = <GoalConversation key={goal.id} team={team} goal={goal} />;
  // Asked for by name (新目標, ⇧⌘N, a link), the box takes the keyboard; as the empty team's
  // default it leaves the focus where it was.
  else panel = <NewGoal team={team} takesFocus={wanted === 'new'} />;
  const stageKey = !allGoals && error ? 'problem' : isPending ? 'loading' : picked;

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: Escape closes a side opened over the conversation.
    <div
      className={styles.chat}
      data-side={side ?? undefined}
      onKeyDown={(event) => {
        if (event.key === 'Escape' && side !== null) {
          event.stopPropagation();
          setSide(null);
        }
      }}
    >
      <div className={styles.goalsSide} id={goalsId}>
        <GoalList
          team={team}
          goals={goals}
          jobs={jobs}
          isLoading={isPending}
          current={goal?.id ?? (picked === 'legacy' ? 'legacy' : null)}
          hasLegacy={legacy.length > 0}
          legacyAsks={legacy.filter(isAskingYou).length}
          onPick={pick}
          onNew={() => pick('new')}
        />
      </div>
      <div className={styles.middle}>
        <IconButton
          label={t('teams.talk.showGoals')}
          icon={side === 'goals' ? <X /> : <ListTree />}
          size="small"
          className={styles.goalsToggle}
          aria-expanded={side === 'goals'}
          aria-controls={goalsId}
          onPress={() => setSide(side === 'goals' ? null : 'goals')}
        />
        <IconButton
          label={t('teams.talk.showScene')}
          icon={side === 'scene' ? <X /> : <UsersRound />}
          size="small"
          className={styles.sceneToggle}
          aria-expanded={side === 'scene'}
          aria-controls={sceneId}
          onPress={() => setSide(side === 'scene' ? null : 'scene')}
        />
        <GoalStage
          stageKey={stageKey}
          order={stageKey === 'loading' ? null : stageOrder(stageKey, goals, jobs)}
        >
          {panel}
        </GoalStage>
      </div>
      <div className={styles.sceneSide} id={sceneId}>
        <ScenePanel team={team} />
      </div>
    </div>
  );
}
