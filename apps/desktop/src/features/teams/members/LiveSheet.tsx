import { ArrowLeftRight, Eye, X } from 'lucide-react';
import { type KeyboardEvent, type ReactNode, useId, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { modelLabel } from '@/features/claudeChat/modelCatalog';
import { TeamCardsScope } from '@/features/claudeChat/team/teamCardsScope';
import { effortLabel } from '@/features/team/effortLabel';
import { LiveTranscript } from '@/features/team/live/LiveTranscript';
import { useJobTranscript } from '@/features/team/live/useJobTranscript';
import { ROLE_MODELS } from '@/features/teams/settings/roles/roleLine';
import { useTeamJobs } from '@/ipc/queries';
import { useTeamActivity, useTeamGoals, useTeamHandoff, useTeamWorkers } from '@/ipc/teamsQueries';
import type { Team, TeamGoal, TeamJob, TeamWorkerView } from '@/ipc/types';
import { type ListMotionRowProps, useListMotion } from '@/lib/motion/useListMotion';
import { useNow } from '@/lib/useFormat';
import { IconButton } from '@/ui/IconButton';
import { CutTip, isCut } from '../board/CutTip';
import { JobStateChip } from '../board/JobStateChip';
import { requestLeadFocus } from '../chat/focusLead';
import { LeadTranscript } from '../chat/LeadTranscript';
import { useLeadChat } from '../chat/leadChat';
import { TalkButton } from '../chat/TalkButton';
import { LoadProblem } from '../LoadProblem';
import { isRunning } from '../model/teamJobs';
import { viewOf, type WorkerKey } from '../model/workers';
import { MemberFace } from '../people/MemberFace';
import { RoleAvatar } from '../roles/RoleAvatar';
import { LEAD_ROLE, roleName } from '../roles/roleName';
import { SlideOver } from '../sheets/SlideOver';
import { useThumb } from '../tasks/useThumb';
import { useCloseSheet, useTeamsNav } from '../useTeamsNav';
import { causeWord, useWhen } from '../words';
import { EffortBars } from './EffortBars';
import styles from './LiveSheet.module.css';
import {
  choiceOf,
  currentTask,
  type HandoverLine,
  handoverLines,
  type LiveStanding,
  ledGoals,
  liveStanding,
  liveTasks,
  seatOf,
} from './liveSheetModel';
import { type WatchItem, WatchTabs } from './WatchTabs';

const TABS = ['live', 'tasks', 'history'] as const;
type LiveTab = (typeof TABS)[number];

/** The side a tab's content comes in from: the tab picked lies that way of the one before. */
function useTabEntrance(tab: LiveTab): 'start' | 'end' | null {
  const last = useRef(tab);
  const side = useRef<'start' | 'end' | null>(null);
  if (last.current !== tab) {
    side.current = TABS.indexOf(tab) > TABS.indexOf(last.current) ? 'end' : 'start';
    last.current = tab;
  }
  return side.current;
}

/** Whole minutes since `since`, for 「工作中 · 12 分」. */
function minutesSince(since: string | null, now: number): number {
  if (since === null) return 0;
  return Math.max(0, Math.floor((now - Date.parse(since)) / 60_000));
}

/**
 * A member's live view (v3「泳道」), in a sheet over the page: how it stands and what it works
 * on, its live conversation (read-only), its tasks here and the times work changed hands to or
 * from it. To change what it does, the person tells 監工, which the footer takes them to.
 */
export function LiveSheet({
  team,
  who,
  isOpen,
  onClose,
}: {
  team: Team;
  who: WorkerKey;
  /** Kept false a moment after closing, while the sheet slides away. */
  isOpen: boolean;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const { data: views, isPending, error, refetch } = useTeamWorkers();
  const view = viewOf(views, who);
  return (
    <SlideOver
      isOpen={isOpen}
      onOpenChange={(open) => !open && onClose()}
      label={t('teams.live.label', { name: view?.name ?? '' })}
    >
      {(close) =>
        view ? (
          <LiveView team={team} view={view} onClose={close} />
        ) : isPending ? (
          // Nothing is said of the member until the list came: no 「找不到」 while it loads.
          <LiveSkeleton label={t('teams.live.loading')} onClose={close} />
        ) : (
          <div className={styles.gone}>
            {!views && error ? (
              <LoadProblem
                error={error}
                title={t('teams.live.loadFailed')}
                onRetry={() => void refetch()}
                isCompact
              />
            ) : (
              <p>{t('teams.live.gone')}</p>
            )}
            <IconButton label={t('common.close')} icon={<X />} onPress={close} />
          </div>
        )
      }
    </SlideOver>
  );
}

function LiveView({
  team,
  view,
  onClose,
}: {
  team: Team;
  view: TeamWorkerView;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const closeSheet = useCloseSheet();
  const tabsId = useId();
  const tabList = useRef<HTMLDivElement>(null);
  const { data: allJobs } = useTeamJobs();
  const { data: goals } = useTeamGoals(team.id);
  const { data: activity } = useTeamActivity(team.id);
  const [tab, setTab] = useState<LiveTab>('live');
  const entrance = useTabEntrance(tab);
  const thumb = useThumb(tabList, `[data-tab="${tab}"]`);
  const [picked, setPicked] = useState<string | undefined>(undefined);
  const [pickedGoal, setPickedGoal] = useState<string | undefined>(undefined);
  const now = useNow(30_000);
  const tasks = liveTasks(view, team, allJobs ?? []);
  const current = currentTask(tasks, picked);
  const led = ledGoals(view, goals ?? []);
  // Everything it works on now: each running task and each goal it leads, any of which can show.
  const running = tasks.filter((job) => isRunning(job.state) || job.id === current?.id);
  // The goal picked while it still leads it, else its task, else the first goal it leads.
  const shownGoal = led.find((goal) => goal.id === pickedGoal) ?? (current ? undefined : led[0]);
  const shownJob = shownGoal ? undefined : current;
  const watchItems: WatchItem[] = [
    ...running.map((job) => ({ id: `job:${job.id}`, label: job.title })),
    ...led.map((goal) => ({
      id: `goal:${goal.id}`,
      label: t('teams.live.leading', { title: goal.title }),
    })),
  ];
  const standing = liveStanding(view, current, led);
  const role =
    team.roles.find((one) => one.id === current?.place?.role) ??
    team.roles.find((one) => one.members.some((member) => seatOf(view, one) === member));
  const seat = seatOf(view, role);
  const choice = choiceOf(view, role);
  const history = handoverLines(view, activity?.entries);

  // To 對話 on the goal it works for: the sheet slides away, back over the step that opened it,
  // and that goal's box takes the focus.
  const tellLead = () => {
    const goal = shownGoal?.id ?? shownJob?.place?.goal ?? led[0]?.id;
    closeSheet({ who: undefined }, { tab: 'chat', ...(goal ? { goal } : {}) });
    requestLeadFocus(goal);
  };

  const move = (event: KeyboardEvent<HTMLDivElement>) => {
    const keys: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1 };
    if (!(event.key in keys)) return;
    event.preventDefault();
    const next = TABS[(TABS.indexOf(tab) + (keys[event.key] ?? 0) + TABS.length) % TABS.length];
    if (!next) return;
    setTab(next);
    tabList.current?.querySelector<HTMLButtonElement>(`[data-tab="${next}"]`)?.focus();
  };

  const tabLabel = (id: LiveTab): ReactNode =>
    id === 'tasks' ? (
      <>
        {t('teams.live.tabs.tasks')}
        <span className={styles.count}>{tasks.length}</span>
      </>
    ) : (
      t(`teams.live.tabs.${id}`)
    );

  return (
    <>
      <header className={styles.head}>
        <MemberFace
          worker={view.worker}
          name={view.name}
          size="large"
          tone={faceTone(standing)}
          badge={
            standing.kind === 'resting' ? 'rest' : standing.kind === 'held' ? 'pause' : undefined
          }
          isFaint={standing.kind === 'held'}
        />
        <div className={styles.titles}>
          <h2 className={styles.name}>{view.name}</h2>
          <p className={styles.sub}>
            {role && <RoleAvatar team={team.id} role={role} size="xs" />}
            {role && <span>{roleName(role, t)}</span>}
            {role && (shownJob || shownGoal) && <span className={styles.sep} aria-hidden="true" />}
            {shownJob ? (
              <span className={styles.subTask}>{shownJob.title}</span>
            ) : shownGoal ? (
              <span className={styles.subTask}>
                {t('teams.live.leading', { title: shownGoal.title })}
              </span>
            ) : null}
          </p>
        </div>
        <StandingChip standing={standing} now={now} />
        <IconButton label={t('common.close')} icon={<X />} onPress={onClose} />
      </header>

      <div className={styles.bar}>
        <div
          ref={tabList}
          role="tablist"
          aria-label={t('teams.live.tabsLabel', { name: view.name })}
          className={styles.tabs}
          {...thumb}
          onKeyDown={move}
        >
          <span className={styles.thumb} aria-hidden="true" />
          {TABS.map((id) => (
            <button
              key={id}
              type="button"
              role="tab"
              id={`${tabsId}-${id}`}
              data-tab={id}
              aria-selected={tab === id}
              aria-controls={`${tabsId}-panel`}
              tabIndex={tab === id ? 0 : -1}
              className={styles.tab}
              onClick={() => setTab(id)}
            >
              {tabLabel(id)}
            </button>
          ))}
        </div>
        <span className={styles.spacer} />
        {(choice.model || choice.effort || seat) && (
          <span className={styles.model}>
            {choice.model && <span>{modelLabel(choice.model, ROLE_MODELS)}</span>}
            {choice.effort && (
              <>
                <EffortBars effort={choice.effort} />
                <span>{effortLabel(choice.effort, t)}</span>
              </>
            )}
            {seat && (
              <>
                {(choice.model || choice.effort) && (
                  <span className={styles.sep} aria-hidden="true" />
                )}
                <span>
                  {t('teams.live.atOnce', { running: seat.running, concurrency: seat.concurrency })}
                </span>
              </>
            )}
          </span>
        )}
      </div>

      <div
        key={tab}
        id={`${tabsId}-panel`}
        role="tabpanel"
        aria-labelledby={`${tabsId}-${tab}`}
        className={styles.body}
        data-enter={entrance ?? undefined}
      >
        {tab === 'live' && watchItems.length > 1 && (
          <WatchTabs
            label={t('teams.live.watching')}
            items={watchItems}
            selected={
              shownGoal ? `goal:${shownGoal.id}` : shownJob ? `job:${shownJob.id}` : undefined
            }
            panel={`${tabsId}-watched`}
            onSelect={(id) => {
              const [kind, ...rest] = id.split(':');
              const pick = rest.join(':');
              if (kind === 'goal') {
                setPickedGoal(pick);
              } else {
                setPicked(pick);
                setPickedGoal(undefined);
              }
            }}
          />
        )}
        {tab === 'live' && (
          <div id={`${tabsId}-watched`} className={styles.watched}>
            {shownJob ? (
              <LiveTask key={shownJob.id} team={team} job={shownJob} />
            ) : shownGoal ? (
              <LiveGoal
                key={shownGoal.id}
                team={team}
                goal={shownGoal}
                isNamed={watchItems.length > 1}
              />
            ) : (
              <p className={styles.empty}>{t('teams.live.nothing', { name: view.name })}</p>
            )}
          </div>
        )}
        {tab === 'tasks' && (
          <TaskRows
            tasks={tasks}
            current={current?.id}
            now={now}
            empty={t('teams.live.noTasks', { name: view.name })}
            onWatch={(job) => {
              setPicked(job);
              setPickedGoal(undefined);
              setTab('live');
            }}
            onDetail={(job) => go({ job }, { push: true })}
          />
        )}
        {tab === 'history' && (
          <HistoryRows
            lines={history}
            jobs={allJobs ?? []}
            goals={goals ?? []}
            empty={t('teams.live.noHistory', { name: view.name })}
          />
        )}
      </div>

      <footer className={styles.foot}>
        <Eye size={16} strokeWidth={1.7} aria-hidden="true" className={styles.footIcon} />
        <span className={styles.footText}>{t('teams.live.readOnly', { name: view.name })}</span>
        <TalkButton onPress={tellLead}>{t('teams.live.tellLead')}</TalkButton>
      </footer>
    </>
  );
}

/** The member's tasks here, newest standing first; one joining or leaving moves the rest. */
function TaskRows({
  tasks,
  current,
  now,
  empty,
  onWatch,
  onDetail,
}: {
  tasks: readonly TeamJob[];
  current: string | undefined;
  now: number;
  empty: string;
  onWatch: (job: string) => void;
  onDetail: (job: string) => void;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const motion = useListMotion(tasks, (job) => job.id);
  if (motion.entries.length === 0) return <p className={styles.empty}>{empty}</p>;
  return (
    <ul className={styles.tasks} {...motion.listProps}>
      {motion.entries.map((entry) => {
        const job = entry.item;
        return (
          <li key={entry.key} {...motion.rowProps(entry)} className={styles.taskRow}>
            <div className={styles.taskLine} data-current={job.id === current || undefined}>
              <TaskWatch
                job={job}
                meta={
                  isRunning(job.state)
                    ? t('teams.live.runningFor', {
                        minutes: minutesSince(job.runStartedAt ?? job.updatedAt, now),
                      })
                    : when.relative(job.updatedAt)
                }
                onWatch={() => onWatch(job.id)}
              />
              <JobStateChip job={job} />
              <TalkButton variant="link" onPress={() => onDetail(job.id)}>
                {t('teams.live.detail')}
              </TalkButton>
            </div>
          </li>
        );
      })}
    </ul>
  );
}

/** A task's title and how long it has run; pressed, the live view follows it. */
function TaskWatch({ job, meta, onWatch }: { job: TeamJob; meta: string; onWatch: () => void }) {
  const title = useRef<HTMLSpanElement>(null);
  return (
    <CutTip content={job.title} isShort={() => isCut(title.current)}>
      <Button className={styles.taskWatch} onPress={onWatch}>
        <span ref={title} className={styles.taskTitle}>
          {job.title}
        </span>
        <span className={styles.taskMeta}>{meta}</span>
      </Button>
    </CutTip>
  );
}

function HistoryRows({
  lines,
  jobs,
  goals,
  empty,
}: {
  lines: readonly HandoverLine[];
  jobs: readonly TeamJob[];
  goals: readonly TeamGoal[];
  empty: string;
}) {
  const motion = useListMotion(lines, (line) => line.id);
  if (motion.entries.length === 0) return <p className={styles.empty}>{empty}</p>;
  return (
    <ol className={styles.history} {...motion.listProps}>
      {motion.entries.map((entry) => (
        <HistoryRow
          key={entry.key}
          line={entry.item}
          jobs={jobs}
          goals={goals}
          row={motion.rowProps(entry)}
        />
      ))}
    </ol>
  );
}

/** The sheet's shape while the team's members are read: the member's head and its tabs. */
function LiveSkeleton({ label, onClose }: { label: string; onClose: () => void }) {
  const { t } = useTranslation();
  return (
    <>
      <header className={styles.head}>
        <span className={styles.skelFace} aria-hidden="true" />
        <div className={styles.titles} role="status" aria-label={label}>
          <span className={styles.skelLine} data-size="name" aria-hidden="true" />
          <span className={styles.skelLine} aria-hidden="true" />
        </div>
        <IconButton label={t('common.close')} icon={<X />} onPress={onClose} />
      </header>
      <div className={styles.bar} aria-hidden="true">
        <span className={styles.skelTabs} />
      </div>
    </>
  );
}

function faceTone(standing: LiveStanding) {
  switch (standing.kind) {
    case 'working':
    case 'leading':
      return 'working' as const;
    case 'resting':
      return 'waiting' as const;
    case 'problem':
      return 'problem' as const;
    default:
      return undefined;
  }
}

function StandingChip({ standing, now }: { standing: LiveStanding; now: number }) {
  const { t } = useTranslation();
  const when = useWhen();
  let tone: 'run' | 'rest' | 'idle' | 'danger';
  let words: string;
  switch (standing.kind) {
    case 'working':
      tone = 'run';
      words = t('teams.live.working', { minutes: minutesSince(standing.since, now) });
      break;
    case 'leading':
      tone = 'run';
      words = t('teams.live.leadingCount', { count: standing.goals });
      break;
    case 'resting':
      tone = 'rest';
      words = standing.until
        ? t('teams.live.restingUntil', { time: when.clock(standing.until) })
        : t('teams.live.resting');
      break;
    case 'held':
      tone = 'idle';
      words = t('teams.live.held');
      break;
    case 'problem':
      tone = 'danger';
      words = t('teams.live.problem');
      break;
    default:
      tone = 'idle';
      words = t('teams.live.idle');
  }
  return (
    <span className={styles.state} data-tone={tone}>
      {words}
    </span>
  );
}

/** The task the member works on: what 監工 asked, then its conversation as it goes. */
function LiveTask({ team, job }: { team: Team; job: TeamJob }) {
  const { t } = useTranslation();
  const when = useWhen();
  const transcript = useJobTranscript(job.id);
  const { data: handoff } = useTeamHandoff(job.id);
  const asked = handoff?.handoff.goal ?? '';
  const lead = team.roles.find((role) => role.id === LEAD_ROLE);
  return (
    <div className={styles.live}>
      {asked && (
        <div className={styles.asked}>
          <span className={styles.askedHead}>
            {lead && <RoleAvatar team={team.id} role={lead} size="xs" />}
            {t('teams.live.asked', { time: when.clock(job.createdAt) })}
          </span>
          <span className={styles.askedText}>{asked}</span>
        </div>
      )}
      <div className={styles.transcript}>
        <LiveTranscript job={job} transcript={transcript} />
      </div>
    </div>
  );
}

/** A main conversation the member leads, followed read-only. */
function LiveGoal({
  team,
  goal,
  isNamed,
}: {
  team: Team;
  goal: TeamGoal;
  /** The tab over it already names the goal. */
  isNamed: boolean;
}) {
  const { t } = useTranslation();
  const chatKey = useLeadChat(goal.id, goal.chat, goal.state);
  return (
    <div className={styles.live}>
      {!isNamed && (
        <div className={styles.asked}>
          <span className={styles.askedHead}>{t('teams.live.leading', { title: goal.title })}</span>
        </div>
      )}
      <div className={styles.transcript}>
        {goal.chat && (
          <TeamCardsScope>
            <LeadTranscript
              chatKey={chatKey}
              team={team}
              goal={goal}
              label={t('teams.lead.transcriptLabel', { title: goal.title })}
              isReadOnly
            />
          </TeamCardsScope>
        )}
      </div>
    </div>
  );
}

function HistoryRow({
  line,
  jobs,
  goals,
  row,
}: {
  line: HandoverLine;
  jobs: readonly TeamJob[];
  goals: readonly TeamGoal[];
  row: ListMotionRowProps;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const cause = line.cause ? causeWord(line.cause as never, t) : null;
  const title =
    line.kind === 'took' || line.kind === 'left'
      ? (jobs.find((job) => job.id === line.job)?.title ?? '')
      : (goals.find((goal) => goal.id === line.goal)?.title ?? '');
  let words: string;
  switch (line.kind) {
    case 'took':
      words = t(line.contextKept ? 'teams.live.history.tookKept' : 'teams.live.history.took', {
        from: line.from,
        title,
      });
      break;
    case 'left':
      words = t('teams.live.history.left', { to: line.to, title });
      break;
    case 'ledGoal':
      words = line.from
        ? t('teams.live.history.ledGoalFrom', { from: line.from, title })
        : t('teams.live.history.ledGoal', { title });
      break;
    case 'leftGoal':
      words = t('teams.live.history.leftGoal', { to: line.to, title });
      break;
  }
  return (
    <li {...row} className={styles.historyRow}>
      <ArrowLeftRight
        size={14}
        strokeWidth={1.8}
        aria-hidden="true"
        className={styles.historyIcon}
      />
      <span className={styles.historyText}>
        <span>{words}</span>
        {cause && <span className={styles.historyCause}>{cause}</span>}
      </span>
      <time className={styles.historyTime} dateTime={line.at}>
        {when.clock(line.at)}
      </time>
    </li>
  );
}
