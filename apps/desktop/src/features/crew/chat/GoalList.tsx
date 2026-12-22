import { Plus } from 'lucide-react';
import { type KeyboardEvent, useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { CrewGoal } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { SkeletonRows } from '@/lib/motion/SkeletonRows';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat, useNow } from '@/lib/useFormat';
import { Tooltip } from '@/ui/Tooltip';
import { newGoalShortcut } from '../crewKeys';
import type { StateWords } from '../model/words';
import { WorkerFace } from '../people/WorkerFace';
import { TalkButton } from '../ui/TalkButton';
import { useWhen } from '../useWhen';
import styles from './GoalList.module.css';
import { GOAL_GROUPS, type GoalGroup, groupGoals, PARTS, type Part, taskParts } from './goalGroups';
import { useGoalWords } from './goalWords';
import { useSelectionMarker } from './useSelectionMarker';
import { leadChatKey } from './watchedChat';

/** The rows the arrow keys walk: every goal, but not one on its way out. */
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
 * The goals column: every conversation with 駕駛員 in three groups, 進行中, 等待中 and 已完成, each
 * with who leads it, how its tasks stand and when it last moved. One highlight marks
 * the open goal and glides to the next; goals that join open into place, and groups open and fold
 * as goals come into them and leave.
 */
export function GoalList({
  goals,
  yours,
  unseen,
  isHandedIn,
  isLoading = false,
  current,
  onPick,
  onNew,
}: {
  goals: readonly CrewGoal[];
  /** How many of each goal's tasks wait for the person (`yourTasksByGoal`). */
  yours: ReadonlyMap<string, number>;
  /** The finished goals not opened since (`useGoalNews`). */
  unseen: ReadonlySet<string>;
  /** The project hands finished work in to its own queue. */
  isHandedIn: boolean;
  /** The goals are still being read: quiet rows stand where they will be. */
  isLoading?: boolean;
  current: string | null;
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
      {t('crew.goals.new')}
    </TalkButton>
  );
  return (
    <nav className={styles.goals} aria-label={t('crew.goals.label')}>
      <div className={styles.head}>
        <h2 className={styles.title}>{t('crew.goals.label')}</h2>
        <span className={styles.count}>
          <span aria-hidden="true">{isLoading ? '–' : format.number(goals.length)}</span>
          {!isLoading && (
            <span className="visually-hidden">
              {t('crew.goals.count', { count: goals.length })}
            </span>
          )}
        </span>
        {shortcut ? (
          <Tooltip content={t('crew.goals.new')} shortcut={shortcut.display}>
            {newButton}
          </Tooltip>
        ) : (
          newButton
        )}
      </div>
      {isLoading ? (
        <div className={styles.scroll}>
          <SkeletonRows label={t('crew.goals.loading')} rows={3} className={styles.skeleton} />
        </div>
      ) : (
        <GoalRows
          goals={goals}
          yours={yours}
          unseen={unseen}
          isHandedIn={isHandedIn}
          current={current}
          onPick={onPick}
        />
      )}
    </nav>
  );
}

function GoalRows({
  goals,
  yours,
  unseen,
  isHandedIn,
  current,
  onPick,
}: {
  goals: readonly CrewGoal[];
  yours: ReadonlyMap<string, number>;
  unseen: ReadonlySet<string>;
  isHandedIn: boolean;
  current: string | null;
  onPick: (goal: string) => void;
}) {
  const { t } = useTranslation();
  const box = useRef<HTMLDivElement>(null);
  const groups = groupGoals(goals, isHandedIn);
  const ordered = GOAL_GROUPS.flatMap((group) => groups[group]);
  const marker = useSelectionMarker(box);
  const firstGroup = GOAL_GROUPS.find((group) => groups[group].length > 0);
  // Tab comes into the column on the open goal, else on its first row.
  const isListed = ordered.some((goal) => goal.id === current);
  const tabStop = isListed ? current : (ordered[0]?.id ?? null);
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: the arrow keys walk the goals in it.
    <div ref={box} className={styles.scroll} onKeyDown={walk}>
      {marker}
      {goals.length === 0 && <p className={styles.none}>{t('crew.goals.none')}</p>}
      {GOAL_GROUPS.map((group) => (
        <Collapse key={group} isOpen={groups[group].length > 0} gap="4px">
          <Group
            group={group}
            isFirst={group === firstGroup}
            goals={groups[group]}
            yours={yours}
            unseen={unseen}
            current={current}
            tabStop={tabStop}
            onPick={onPick}
          />
        </Collapse>
      ))}
    </div>
  );
}

function Group({
  group,
  isFirst,
  goals,
  yours,
  unseen,
  current,
  tabStop,
  onPick,
}: {
  group: GoalGroup;
  isFirst: boolean;
  goals: readonly CrewGoal[];
  yours: ReadonlyMap<string, number>;
  unseen: ReadonlySet<string>;
  current: string | null;
  tabStop: string | null;
  onPick: (goal: string) => void;
}) {
  const { t } = useTranslation();
  const words = useGoalWords();
  const when = useWhen();
  const now = useNow(30_000);
  const headingId = useId();
  // Each group its own list: a goal that moves to another group folds out of this one and opens
  // in that one, so nothing slides across the groups' headings.
  const motion = useListMotion(goals, (goal) => goal.id);
  return (
    <section className={styles.group} data-first={isFirst || undefined} aria-labelledby={headingId}>
      <h3 id={headingId} className={styles.lab}>
        {t(`crew.goals.groups.${group}`)}
      </h3>
      <ul className={styles.list} {...motion.listProps}>
        {motion.entries.map((entry) => (
          <li key={entry.key} {...motion.rowProps(entry)}>
            <GoalItem
              goal={entry.item}
              parts={taskParts(entry.item, yours.get(entry.item.id) ?? 0)}
              group={group}
              isCurrent={!entry.isExiting && entry.item.id === current}
              isUnseen={unseen.has(entry.item.id)}
              isTabStop={entry.item.id === tabStop}
              when={when.ago(entry.item.updatedAt, now)}
              changed={t('crew.goals.changed', { time: when.clock(entry.item.updatedAt) })}
              words={words(entry.item)}
              onPick={onPick}
            />
          </li>
        ))}
      </ul>
    </section>
  );
}

function GoalItem({
  goal,
  parts,
  group,
  isCurrent,
  isUnseen,
  isTabStop,
  when,
  changed,
  words,
  onPick,
}: {
  goal: CrewGoal;
  parts: Readonly<Record<Part, number>>;
  group: GoalGroup;
  isCurrent: boolean;
  /** It finished and was not opened since. */
  isUnseen: boolean;
  isTabStop: boolean;
  /** When it last changed: in brief, and in words. */
  when: string;
  changed: string;
  words: StateWords;
  onPick: (goal: string) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  // Only a goal whose conversation shows is watched: its lead's face is lit while it answers.
  const isReplying = useChatStore((state) => state.chats[leadChatKey(goal.id)]?.isRunning === true);
  const { needsYou } = goal.counts;
  const time = (
    <span className={styles.when} title={changed}>
      {when}
    </span>
  );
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
        <span className={styles.goalTitle} title={goal.title}>
          {goal.title || t('crew.goals.untitled')}
        </span>
        {needsYou > 0 && (
          <span className={styles.yours}>
            <span aria-hidden="true">{format.number(needsYou)}</span>
            <span className="visually-hidden">
              {t('crew.goals.parts.needsYou', { count: needsYou })}
            </span>
          </span>
        )}
        {isUnseen && (
          <>
            <span className={styles.unseen} aria-hidden="true" />
            <span className="visually-hidden">{t('crew.goals.unseen')}</span>
          </>
        )}
        {group === 'done' && time}
      </span>
      {group !== 'done' && (
        <span className={styles.line} data-tone={words.tone}>
          {group === 'waiting' ? (
            <span className={styles.dot} aria-hidden="true" />
          ) : (
            goal.lead && (
              <WorkerFace
                worker={goal.lead.worker}
                name={goal.lead.name}
                size={16}
                dot={isReplying ? 'working' : undefined}
              />
            )
          )}
          <span className={styles.lineText} title={words.text}>
            {words.text}
          </span>
          {time}
        </span>
      )}
      {group !== 'done' && <Strip counts={parts} />}
    </button>
  );
}

/** The goal's tasks as one thin bar; nothing before it has any. */
function Strip({ counts }: { counts: Readonly<Record<Part, number>> }) {
  const { t } = useTranslation();
  const format = useFormat();
  const parts = PARTS.filter((part) => counts[part] > 0);
  if (parts.length === 0) return null;
  return (
    <span
      className={styles.strip}
      role="img"
      aria-label={t('crew.goals.progress', {
        count: parts.reduce((sum, part) => sum + counts[part], 0),
        parts: format.list(
          parts.map((part) => t(`crew.goals.parts.${part}`, { count: counts[part] })),
        ),
      })}
    >
      {parts.map((part) => (
        <i key={part} data-part={part} style={{ flexGrow: counts[part] }} />
      ))}
    </span>
  );
}
