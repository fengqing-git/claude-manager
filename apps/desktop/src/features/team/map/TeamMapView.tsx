import { Orbit } from 'lucide-react';
import { useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useInstances } from '@/ipc/queries';
import type { InstanceId, TeamJob } from '@/ipc/types';
import { EmptyState } from '@/ui/EmptyState';
import { useBoardContext } from '../orders/useBoardContext';
import { type GoalMemory, leaderMap, leaderSummaries, pickLeader } from './mapModel';
import styles from './TeamMapView.module.css';
import { useGoalTitles } from './useGoalTitles';
import { LeaderSwitcher } from './view/LeaderSwitcher';
import { MapCanvas } from './view/MapCanvas';

/** The main account the person last chose, for as long as the app runs. */
let chosenLeader: InstanceId | null = null;

/**
 * The 地圖 tab: one main account at a time, its conversations as goals around it and their
 * tasks around those, for knowing at a glance what runs and how far each goal is.
 */
export function TeamMapView({
  jobs,
  onOpenJob,
  goalTitles,
  centreName,
}: {
  jobs: readonly TeamJob[];
  onOpenJob: (job: string) => void;
  /** Titles of the conversations by session, when they are known (a team's goals). */
  goalTitles?: ReadonlyMap<string, string>;
  /** What the centre is called when it is not an account: a team. */
  centreName?: string;
}) {
  const { t } = useTranslation();
  const context = useBoardContext();
  const { data: instances } = useInstances();
  const order = useMemo(() => (instances ?? []).map((view) => view.instance.id), [instances]);
  const summaries = useMemo(() => leaderSummaries(jobs, order, context), [jobs, order, context]);
  const [chosen, setChosen] = useState<InstanceId | null>(chosenLeader);
  // Without a choice, the busiest account is picked once and kept: the map never switches by
  // itself, and a choice that has no tasks for a moment comes back when it has some again.
  const picked = useRef<InstanceId | null>(null);
  const has = (leader: InstanceId | null) =>
    leader !== null && summaries.some((summary) => summary.leader === leader);
  if (!has(picked.current)) picked.current = pickLeader(summaries, null);
  const leader = has(chosen) ? chosen : picked.current;
  const choose = (next: InstanceId) => {
    chosenLeader = next;
    setChosen(next);
  };
  const [isGoalOpen, setGoalOpen] = useState(false);

  const memories = useRef(new Map<InstanceId, GoalMemory>());
  const map = useMemo(() => {
    if (!leader) return null;
    let memory = memories.current.get(leader);
    if (!memory) {
      memory = new Map();
      memories.current.set(leader, memory);
    }
    return leaderMap(leader, jobs, context, memory);
  }, [leader, jobs, context]);
  const titleOf = useGoalTitles(leader, goalTitles);

  if (!leader || !map) {
    return (
      <div className={styles.empty}>
        <EmptyState
          icon={<Orbit />}
          title={t('teamMap.empty.title')}
          description={t('teamMap.empty.body')}
        />
      </div>
    );
  }
  const instance =
    centreName === undefined
      ? (instances?.find((view) => view.instance.id === leader)?.instance ?? null)
      : null;
  return (
    <div className={styles.view}>
      <MapCanvas
        key={leader}
        map={map}
        instance={instance}
        name={centreName ?? instance?.name ?? t('teamMap.centre.unknown')}
        titleOf={titleOf}
        onOpenJob={onOpenJob}
        onOpenChange={setGoalOpen}
      />
      {/* Outside the map, which starts afresh for each account, so the focus stays on it. */}
      {summaries.length > 1 && !isGoalOpen && (
        <LeaderSwitcher
          summaries={summaries}
          instances={instances}
          value={leader}
          onChange={choose}
        />
      )}
    </div>
  );
}
