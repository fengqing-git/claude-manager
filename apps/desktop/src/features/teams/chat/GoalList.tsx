import { Archive, Plus } from 'lucide-react';
import { type KeyboardEvent, useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { useTeamWorkers } from '@/ipc/teamsQueries';
import type { Team, TeamGoal, TeamJob, TeamWorkerView } from '@/ipc/types';
import { joinedCjk } from '@/lib/format';
import { Collapse } from '@/lib/motion/Collapse';
import { SkeletonRows } from '@/lib/motion/SkeletonRows';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat, useNow } from '@/lib/useFormat';
import { Tooltip } from '@/ui/Tooltip';
import { useOpenCards } from '../dispatch/useOpenCards';
import { MemberFace } from '../people/MemberFace';
import { roleName } from '../roles/roleName';
import { newGoalShortcut } from '../teamsKeys';
import { useWhen } from '../words';
import styles from './GoalList.module.css';
import {
  GOAL_GROUPS,
  type GoalEntry,
  type GoalGroup,
  groupGoals,
  stripSegments,
  TONE_ORDER,
} from './goalGroups';
import { goalWaitOf } from './goalWait';
import { leadChatKey } from './leadChat';
import { TalkButton } from './TalkButton';
import { useSelectionMarker } from './useSelectionMarker';

const DAY_MS = 24 * 60 * 60_000;

/** When a goal last moved: 「現在」, 「8 分鐘前」, 「昨天」, then the date. */
function useGoalWhen() {
  const { t } = useTranslation();
  const format = useFormat();
  return (at: string, now: number): string => {
    const ms = Date.parse(at);
    if (now - ms < 60_000) return t('teams.goals.now');
    const day = new Date(ms).toDateString();
    if (day === new Date(now).toDateString()) return format.relative(at, now);
    if (day === new Date(now - DAY_MS).toDateString()) {
      return new Intl.RelativeTimeFormat(format.locale, { numeric: 'auto' }).format(-1, 'day');
    }
    return new Intl.DateTimeFormat(format.locale, { month: 'numeric', day: 'numeric' }).format(ms);
  };
}

/** The words under a goal's title: what its tasks do, or what it waits for. */
function useGoalWords(team: Team, workers: readonly TeamWorkerView[] | undefined) {
  const { t } = useTranslation();
  const when = useWhen();
  const waiting = (entry: GoalEntry): string => {
    const wait = goalWaitOf(entry.goal, team, workers);
    switch (wait?.kind) {
      case 'engine':
        return t('teams.goals.enginePaused');
      case 'folder':
        return t('teams.goals.folderNotShared');
      case 'notReady':
        return t('teams.goals.notReady');
      case 'held':
        return t('teams.goals.leadHeld', { name: wait.lead.name });
      case 'until':
        return t('teams.goals.leadWait', { name: wait.lead.name, time: when.clock(wait.until) });
      case 'member':
        return t('teams.goals.leadWaitNoTime', { name: wait.lead.name });
      case 'nobody':
        return t('teams.goals.noLead');
    }
    if (entry.goal.menuSince !== undefined) return t('teams.goals.menuBlocked');
    if (entry.progress.standing.kind === 'needsYou') return t('teams.goals.needsYou');
    if (entry.progress.standing.kind === 'decide') return t('teams.goals.decide');
    const job = entry.quotaWait;
    if (job) {
      const role = team.roles.find((one) => one.id === job.place?.role);
      const until = job.waiting?.until;
      if (!role) {
        return until
          ? t('teams.goals.memberWait', { time: when.clock(until) })
          : t('teams.goals.memberWaitNoTime');
      }
      const name = roleName(role, t);
      return joinedCjk(
        until
          ? t('teams.goals.roleWait', { role: name, time: when.clock(until) })
          : t('teams.goals.roleWaitNoTime', { role: name }),
      );
    }
    return t('teams.goals.paused');
  };
  const running = ({ goal, progress, counts }: GoalEntry): string => {
    if (progress.total === 0) {
      return goal.state === 'starting' ? t('teams.goals.starting') : t('teams.goals.empty');
    }
    if (progress.standing.kind === 'review') return t('teams.goals.review');
    if (counts.active > 0) return t('teams.goals.activeCount', { count: counts.active });
    if (counts.todo > 0) return t('teams.goals.queuedCount', { count: counts.todo });
    return t('teams.goals.failedCount', { count: counts.failed });
  };
  return { waiting, running };
}

/** The rows the arrow keys walk: every goal and 舊紀錄, but not one on its way out. */
function navigable(box: HTMLElement): HTMLElement[] {
  return [...box.querySelectorAll<HTMLElement>('[data-goal-nav]')].filter(
    (row) => !row.closest('[inert]'),
  );
}

/** ↑ ↓ Home End move along the column; Return or Space opens what has the focus. */
function walk(event: KeyboardEvent<HTMLElement>) {
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  const rows = navigable(event.currentTarget);
  const at = rows.indexOf(document.activeElement as HTMLElement);
  if (at < 0) return;
  const to =
    event.key === 'ArrowDown'
      ? Math.min(at + 1, rows.length - 1)
      : event.key === 'ArrowUp'
        ? Math.max(at - 1, 0)
        : event.key === 'Home'
          ? 0
          : event.key === 'End'
            ? rows.length - 1
            : null;
  if (to === null) return;
  event.preventDefault();
  rows[to]?.focus();
  rows[to]?.scrollIntoView({ block: 'nearest' });
}

/**
 * The goals column: every main conversation of the team in three groups, 進行中, 等待中 and
 * 已完成, each with who leads it, how its tasks stand and when it last moved. One highlight marks
 * the open goal and glides to the next; goals that join open into place, and groups open and fold
 * as goals come into them and leave.
 */
export function GoalList({
  team,
  goals,
  jobs,
  isLoading = false,
  current,
  hasLegacy,
  legacyAsks,
  onPick,
  onNew,
}: {
  team: Team;
  goals: readonly TeamGoal[];
  jobs: readonly TeamJob[];
  /** The goals are still being read: quiet rows stand where they will be. */
  isLoading?: boolean;
  current: string | null;
  hasLegacy: boolean;
  /** Old tasks stopped on a question for the owner. */
  legacyAsks: number;
  onPick: (goal: string) => void;
  onNew: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const shortcut = newGoalShortcut();
  const newButton = (
    <TalkButton
      variant="primary"
      size="small"
      className={styles.new}
      icon={<Plus size={14} strokeWidth={1.9} aria-hidden="true" />}
      onPress={onNew}
    >
      {t('teams.goals.new')}
    </TalkButton>
  );
  return (
    <nav className={styles.goals} aria-label={t('teams.goals.label')}>
      <div className={styles.head}>
        <h2 className={styles.title}>{t('teams.goals.label')}</h2>
        <span className={styles.count}>
          <span aria-hidden="true">{isLoading ? '–' : format.number(goals.length)}</span>
          {!isLoading && (
            <span className="visually-hidden">
              {t('teams.goals.count', { count: goals.length })}
            </span>
          )}
        </span>
        {shortcut ? (
          <Tooltip content={t('teams.goals.new')} shortcut={shortcut.display}>
            {newButton}
          </Tooltip>
        ) : (
          newButton
        )}
      </div>
      {isLoading ? (
        <div className={styles.scroll}>
          <SkeletonRows label={t('teams.goals.loading')} rows={3} className={styles.skeleton} />
        </div>
      ) : (
        <GoalRows
          team={team}
          goals={goals}
          jobs={jobs}
          current={current}
          hasLegacy={hasLegacy}
          legacyAsks={legacyAsks}
          onPick={onPick}
        />
      )}
    </nav>
  );
}

function GoalRows({
  team,
  goals,
  jobs,
  current,
  hasLegacy,
  legacyAsks,
  onPick,
}: {
  team: Team;
  goals: readonly TeamGoal[];
  jobs: readonly TeamJob[];
  current: string | null;
  hasLegacy: boolean;
  legacyAsks: number;
  onPick: (goal: string) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const box = useRef<HTMLDivElement>(null);
  const openCards = useOpenCards(team.id);
  const groups = groupGoals(goals, jobs, openCards);
  const ordered = GOAL_GROUPS.flatMap((group) => groups[group]);
  const marker = useSelectionMarker(box);
  const firstGroup = GOAL_GROUPS.find((group) => groups[group].length > 0);
  // Tab comes into the column on the open goal, else on its first row.
  const isListed =
    current === 'legacy' ? hasLegacy : ordered.some((entry) => entry.goal.id === current);
  const tabStop = isListed ? current : (ordered[0]?.goal.id ?? (hasLegacy ? 'legacy' : null));
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: the arrow keys walk the goals in it.
    <div ref={box} className={styles.scroll} onKeyDown={walk}>
      {marker}
      {goals.length === 0 && <p className={styles.none}>{t('teams.goals.none')}</p>}
      {GOAL_GROUPS.map((group) => (
        <Collapse key={group} isOpen={groups[group].length > 0} gap="4px">
          <Group
            group={group}
            team={team}
            isFirst={group === firstGroup}
            entries={groups[group]}
            current={current}
            tabStop={tabStop}
            onPick={onPick}
          />
        </Collapse>
      ))}
      {hasLegacy && (
        <button
          type="button"
          className={styles.legacy}
          data-goal-nav
          tabIndex={tabStop === 'legacy' ? 0 : -1}
          aria-current={current === 'legacy' ? 'true' : undefined}
          aria-label={
            legacyAsks > 0 ? t('teams.goals.legacyAsks', { count: legacyAsks }) : undefined
          }
          onClick={() => onPick('legacy')}
        >
          <Archive size={14} strokeWidth={1.75} aria-hidden="true" />
          <span className={styles.legacyText}>{t('teams.goals.legacy')}</span>
          {legacyAsks > 0 && (
            <span className={styles.legacyCount} aria-hidden="true">
              {format.number(legacyAsks)}
            </span>
          )}
        </button>
      )}
    </div>
  );
}

function Group({
  group,
  team,
  isFirst,
  entries,
  current,
  tabStop,
  onPick,
}: {
  group: GoalGroup;
  team: Team;
  isFirst: boolean;
  entries: readonly GoalEntry[];
  current: string | null;
  tabStop: string | null;
  onPick: (goal: string) => void;
}) {
  const { t } = useTranslation();
  const { data: workers } = useTeamWorkers();
  const words = useGoalWords(team, workers);
  const when = useGoalWhen();
  const now = useNow(30_000);
  const headingId = useId();
  // Each group its own list: a goal that moves to another group folds out of this one and opens
  // in that one, so nothing slides across the groups' headings.
  const motion = useListMotion(entries, (entry) => entry.goal.id);
  return (
    <section className={styles.group} data-first={isFirst || undefined} aria-labelledby={headingId}>
      <h3 id={headingId} className={styles.lab}>
        {t(`teams.goals.groups.${group}`)}
      </h3>
      <ul className={styles.list} {...motion.listProps}>
        {motion.entries.map((motionEntry) => {
          const entry = motionEntry.item;
          return (
            <li key={motionEntry.key} {...motion.rowProps(motionEntry)}>
              <GoalItem
                entry={entry}
                isCurrent={!motionEntry.isExiting && entry.goal.id === current}
                isTabStop={entry.goal.id === tabStop}
                when={(at, isNow) => (isNow ? t('teams.goals.now') : when(at, now))}
                words={entry.group === 'waiting' ? words.waiting(entry) : words.running(entry)}
                onPick={onPick}
              />
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function GoalItem({
  entry,
  isCurrent,
  isTabStop,
  when,
  words,
  onPick,
}: {
  entry: GoalEntry;
  isCurrent: boolean;
  isTabStop: boolean;
  when: (at: string, isNow: boolean) => string;
  words: string;
  onPick: (goal: string) => void;
}) {
  const { t } = useTranslation();
  const { goal, group } = entry;
  // Only a goal whose conversation shows is watched: its lead's face breathes while it answers.
  const isReplying = useChatStore((state) => state.chats[leadChatKey(goal.id)]?.isRunning === true);
  const title = goal.title || t('teams.goals.untitled');
  return (
    <button
      type="button"
      className={styles.goal}
      data-group={group}
      data-goal-nav
      tabIndex={isTabStop ? 0 : -1}
      aria-current={isCurrent ? 'true' : undefined}
      onClick={() => onPick(goal.id)}
    >
      <span className={styles.top}>
        <span className={styles.goalTitle}>{title}</span>
        <span className={styles.when}>{when(goal.updatedAt, isReplying)}</span>
      </span>
      {group === 'running' && (
        <span className={styles.line}>
          {goal.lead && (
            <>
              <MemberFace
                worker={goal.lead.worker}
                name={goal.lead.name}
                size="tiny"
                tone={isReplying ? 'working' : undefined}
                className={styles.face}
              />
              <span className={styles.host}>
                {t('teams.goals.hosts', { name: goal.lead.name })}
              </span>
              <span className={styles.sep} aria-hidden="true" />
            </>
          )}
          <span className={styles.lineText}>{words}</span>
        </span>
      )}
      {group === 'waiting' && (
        <span className={styles.line} data-tone="rest">
          <span className={styles.dot} aria-hidden="true" />
          <span className={styles.lineText}>{words}</span>
        </span>
      )}
      {group !== 'done' && entry.progress.total > 0 && <Strip entry={entry} />}
    </button>
  );
}

function Strip({ entry }: { entry: GoalEntry }) {
  const { t } = useTranslation();
  const format = useFormat();
  const { counts, progress } = entry;
  const parts = TONE_ORDER.filter((tone) => counts[tone] > 0).map((tone) =>
    t(`teams.goals.parts.${tone}`, { count: counts[tone] }),
  );
  return (
    <span
      className={styles.strip}
      role="img"
      aria-label={t('teams.goals.progressLabel', {
        count: progress.total,
        parts: format.list(parts),
      })}
    >
      {stripSegments(progress.segments).map((segment, index) => (
        <i
          // biome-ignore lint/suspicious/noArrayIndexKey: a segment is its place in the strip.
          key={index}
          data-tone={segment.tone}
          style={{ flexGrow: segment.weight }}
        />
      ))}
    </span>
  );
}
