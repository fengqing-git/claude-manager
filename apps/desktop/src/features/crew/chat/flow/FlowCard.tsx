import { ChevronDown, CircleCheck, Hourglass, TriangleAlert } from 'lucide-react';
import { useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewFlow } from '@/ipc/crewOpsQueries';
import type { CrewBranchHealth, CrewFlow, CrewGoal, CrewProject } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat, useNow } from '@/lib/useFormat';
import { useMediaQuery } from '@/lib/useMediaQuery';
import { classNames } from '@/ui/classNames';
import { IconButton } from '@/ui/IconButton';
import { useScrollEdges } from '../../ui/scrollEdges';
import { TalkButton } from '../../ui/TalkButton';
import { useWhen } from '../../useWhen';
import conversation from '../Conversation.module.css';
import styles from './FlowCard.module.css';
import { FlowDecisions } from './FlowDecisions';
import { FlowQuota } from './FlowQuota';
import { isStale, stuckStage, waitingSince } from './flowModel';
import { useFlowFold } from './useFlowFold';

/** Windows with no room for the whole card and what is under it. */
const SHORT = {
  /** What the goal waits for on the person, whole as well. */
  wait: '(max-height: 800px)',
  /** The list of its background tasks, some rows of it. */
  tasks: '(max-height: 920px)',
};

/** A goal none of whose tasks has started yet has nothing flowing. */
function hasWork(goal: CrewGoal): boolean {
  return Object.values(goal.counts).some((count) => count > 0);
}

/** A figure not known, or not there: a quiet dash, said in words to a screen reader. */
function Dash({ words }: { words: string }) {
  return (
    <>
      <span aria-hidden="true">–</span>
      <span className="visually-hidden">{words}</span>
    </>
  );
}

/** Today's merges into the work branch, the largest figure, and yesterday's beside it. */
function Landed({ flow }: { flow: CrewFlow | undefined }) {
  const { t } = useTranslation();
  const format = useFormat();
  const first = useRef(flow?.landedToday);
  // Only a figure that changes while it is in sight rises into place.
  const isNew = flow?.landedToday !== first.current;
  return (
    <div className={styles.landed}>
      <span className={styles.landedLabel} aria-hidden="true">
        {t('crewPanels.flow.today')}
      </span>
      <span className={styles.landedLine} aria-hidden="true">
        <span
          key={flow?.landedToday ?? 'unknown'}
          className={styles.number}
          data-new={isNew || undefined}
          data-unknown={flow === undefined || undefined}
        >
          {flow ? format.number(flow.landedToday) : '–'}
        </span>
        {flow && (
          <span className={styles.yesterday}>
            {t('crewPanels.flow.yesterday', { count: format.number(flow.landedYesterday) })}
          </span>
        )}
      </span>
      <span className="visually-hidden">
        {flow
          ? t('crewPanels.flow.landed', {
              today: flow.landedToday,
              yesterday: flow.landedYesterday,
            })
          : `${t('crewPanels.flow.today')} ${t('crewPanels.flow.unknown')}`}
      </span>
    </div>
  );
}

/** The work branch's light as the project's merge queue last said, faded once it is old. */
function Branch({
  branch,
  canReport,
  now,
}: {
  branch: CrewBranchHealth | undefined;
  /** The project has a status command, which says it. */
  canReport: boolean;
  now: number;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  if (!branch) {
    const words = t(canReport ? 'crewPanels.flow.branchWaiting' : 'crewPanels.flow.branchNone');
    return (
      <span className={styles.branch} data-state="unknown" title={words}>
        <Dash words={words} />
      </span>
    );
  }
  const isOld = isStale(branch, now);
  const read = t('crewPanels.flow.readAt', { time: when.clock(branch.at) });
  return (
    <span
      className={styles.branch}
      data-state={branch.state}
      data-stale={isOld || undefined}
      title={read}
    >
      <span className={styles.light} aria-hidden="true" />
      {t(`crewPanels.flow.${branch.state}`)}
      {isOld && <span className="visually-hidden">{read}</span>}
    </span>
  );
}

/** How much waits for the work branch, for how long on average, and how the branch stands. */
function Facts({
  flow,
  canReport,
  now,
}: {
  flow: CrewFlow | undefined;
  canReport: boolean;
  now: number;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const unknown = <Dash words={t('crewPanels.flow.unknown')} />;
  const since = flow ? waitingSince(flow) : null;
  return (
    <dl className={styles.facts}>
      <div className={styles.fact}>
        <dt>{t('crewPanels.flow.queue')}</dt>
        <dd>{flow ? t('crewPanels.flow.tasks', { count: flow.queue }) : unknown}</dd>
      </div>
      <div className={styles.fact}>
        <dt>{t('crewPanels.flow.wait')}</dt>
        <dd data-quiet={since === null || undefined}>
          {!flow ? (
            unknown
          ) : since ? (
            when.span(since, now)
          ) : (
            <Dash words={t('crewPanels.flow.noWait')} />
          )}
        </dd>
      </div>
      <div className={styles.fact}>
        <dt>{t('crewPanels.flow.branch')}</dt>
        <dd>{flow ? <Branch branch={flow.branch} canReport={canReport} now={now} /> : unknown}</dd>
      </div>
    </dl>
  );
}

/** Only the one stage that holds the most up; its line stays while nothing does. */
function Stuck({
  flow,
  now,
  isUnread,
  onRetry,
}: {
  flow: CrewFlow | undefined;
  now: number;
  isUnread: boolean;
  onRetry: () => void;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  if (!flow) {
    return isUnread ? (
      <p className={styles.stuck} data-state="unread">
        <TriangleAlert className={styles.stuckIcon} aria-hidden="true" />
        <span className={styles.stuckWords}>{t('crewPanels.flow.unread')}</span>
        <TalkButton variant="link" onPress={onRetry}>
          {t('crew.retry')}
        </TalkButton>
      </p>
    ) : (
      <p className={styles.stuck} aria-hidden="true" />
    );
  }
  const stage = stuckStage(flow);
  if (!stage) {
    return (
      <p className={styles.stuck} data-state="calm">
        <CircleCheck className={styles.stuckIcon} aria-hidden="true" />
        <span className={styles.stuckWords}>{t('crewPanels.flow.calm')}</span>
      </p>
    );
  }
  const words = t('crewPanels.flow.stuckAt', {
    stage: t(`crewPanels.flow.stages.${stage.step}`),
    count: stage.count,
    wait: when.span(stage.oldest, now),
  });
  return (
    <p className={styles.stuck} data-state="stuck" data-step={stage.step}>
      <Hourglass className={styles.stuckIcon} aria-hidden="true" />
      <span className={styles.stuckWords} title={words}>
        <span className={styles.stuckLabel}>{t('crewPanels.flow.stuck')}</span> {words}
      </span>
    </p>
  );
}

interface FlowCardProps {
  project: CrewProject;
  goal: CrewGoal;
  /** What needs the room under the card, which gives way to it. */
  makesRoomFor?: keyof typeof SHORT;
}

function Card({ project, goal, makesRoomFor }: FlowCardProps) {
  const { t } = useTranslation();
  const now = useNow(30_000);
  const labelId = useId();
  const restId = useId();
  const isCrowded = useMediaQuery(SHORT[makesRoomFor ?? 'wait']) && makesRoomFor !== undefined;
  const [isFolded, setFolded] = useFlowFold(isCrowded);
  const [scrolls, setScrolls] = useState(false);
  const edges = useScrollEdges('y', setScrolls);
  const { data: flow, error, refetch } = useCrewFlow(project.id, goal.id);
  const canReport = project.handIn?.status !== undefined;
  return (
    <section
      className={styles.card}
      data-fold={isFolded ? 'folded' : 'open'}
      data-crowded={isCrowded || undefined}
      aria-labelledby={labelId}
    >
      <h3 id={labelId} className="visually-hidden">
        {t('crewPanels.flow.label')}
      </h3>
      <div className={styles.summary}>
        <Landed flow={flow} />
        <Facts flow={flow} canReport={canReport} now={now} />
        <IconButton
          className={styles.fold}
          size="small"
          label={t(isFolded ? 'crewPanels.flow.unfold' : 'crewPanels.flow.fold')}
          icon={<ChevronDown className={styles.chevron} />}
          aria-expanded={!isFolded}
          aria-controls={restId}
          onPress={() => setFolded(!isFolded)}
        />
      </div>
      <div
        ref={edges}
        id={restId}
        className={classNames(styles.details, conversation.givesWay)}
        // Scrolling, it takes the keyboard as well (WebKit gives a scroller no focus of its own).
        {...(scrolls && { role: 'group', 'aria-labelledby': labelId, tabIndex: 0 })}
      >
        {/* For want of room it folds and comes back at once; only a press is animated. */}
        <Collapse key={isCrowded ? 'crowded' : 'free'} isOpen={!isFolded}>
          <div className={styles.rest}>
            <Stuck flow={flow} now={now} isUnread={error !== null} onRetry={() => void refetch()} />
            <FlowQuota project={project} now={now} />
            <FlowDecisions project={project} goal={goal} />
          </div>
        </Collapse>
      </div>
    </section>
  );
}

/**
 * 「流動」(docs/crew.md〈流動〉): at the top of a goal, how its work flows into the work branch.
 * Today's merges there largest; then what waits for the branch, how long on average and the
 * branch's light; the one most stuck stage; each account's week; and the few things the person
 * decides here. Every figure keeps its place, so a glance finds it where it was. While the goal
 * waits for the person, or its background tasks are listed, in a short window, it is one line
 * until they open it.
 */
export function FlowCard(props: FlowCardProps) {
  const isShown = hasWork(props.goal);
  return (
    <Collapse isOpen={isShown} className={styles.frame}>
      {isShown && <Card {...props} />}
    </Collapse>
  );
}
