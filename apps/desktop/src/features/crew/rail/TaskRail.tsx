import { ListChecks, X } from 'lucide-react';
import { type KeyboardEvent, useCallback, useId, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewOpenTasks } from '@/ipc/crewQueries';
import type { CrewGoal, CrewProject } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { IconButton } from '@/ui/IconButton';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { requestLeadFocus } from '../chat/focusLead';
import { railOf } from '../model/rail';
import { useKeptScroll } from '../motion/keptScroll';
import { mayMove } from '../motion/motion';
import { placeOf } from '../placeMemory';
import { LoadProblem } from '../ui/LoadProblem';
import { useScrollEdges } from '../ui/scrollEdges';
import { TalkButton } from '../ui/TalkButton';
import { ClosedTasks } from './ClosedTasks';
import { MemberChips, membersIn } from './MemberChips';
import { OpenTasks } from './OpenTasks';
import styles from './TaskRail.module.css';

export type RailScope = 'goal' | 'all';

/** The scope the person left this project with: the open goal's tasks unless they chose all. */
export function keptScope(project: string): RailScope {
  return placeOf(project)?.scope === 'all' ? 'all' : 'goal';
}

/** The goal whose tasks the rail shows: the open one, unless every goal's are asked for. */
export function scopedGoal(scope: RailScope, goal: CrewGoal | undefined): string | null {
  return scope === 'goal' && goal ? goal.id : null;
}

/** The rows the arrow keys can reach, top to bottom: none on their way out. */
function rowButtons(rail: HTMLElement): HTMLElement[] {
  return [...rail.querySelectorAll<HTMLElement>('[data-task-open], [data-fold-open]')].filter(
    (button) => !button.closest('[data-exiting], [inert]'),
  );
}

/** ↑ ↓ Home End walk the rows; Return opens, ⌘Return in the middle. */
function walk(event: KeyboardEvent<HTMLElement>) {
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  if (!['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key)) return;
  const from = event.target as HTMLElement;
  if (!from.matches('[data-task-open], [data-fold-open]')) return;
  const buttons = rowButtons(event.currentTarget);
  const at = buttons.indexOf(from);
  if (at < 0) return;
  const index =
    event.key === 'Home'
      ? 0
      : event.key === 'End'
        ? buttons.length - 1
        : at + (event.key === 'ArrowDown' ? 1 : -1);
  // At an end the key still belongs to the rail, so the column never scrolls instead.
  event.preventDefault();
  const target = buttons[index];
  if (!target || target === from) return;
  target.focus({ preventScroll: true });
  target.scrollIntoView({ block: 'nearest', behavior: mayMove() ? 'smooth' : 'auto' });
}

/**
 * The tasks of the open goal, or of every goal: what needs the person first, then what works,
 * what 監工 has to handle and what waits; what is closed folds away at the end. A row opens its
 * task at the side, ⌘-clicked in the middle.
 */
export function TaskRail({
  project,
  goal,
  scope,
  onScope,
  openTask,
  isDrawer,
  onOpen,
  onClose,
}: {
  project: CrewProject;
  /** The goal the conversation shows; none for a new goal. */
  goal: CrewGoal | undefined;
  scope: RailScope;
  onScope: (scope: RailScope) => void;
  /** The task open in the middle. */
  openTask: string | undefined;
  /** It lies over the conversation in a narrow window, with a way to close it. */
  isDrawer: boolean;
  onOpen: (task: string, at: 'side' | 'middle') => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const titleId = useId();
  const { data: tasks, error, refetch } = useCrewOpenTasks(project.id);
  const [picked, setPicked] = useState<string | null>(null);
  const goalId = scopedGoal(scope, goal);
  const members = useMemo(
    () => membersIn(project.members, tasks ?? [], goalId),
    [project.members, tasks, goalId],
  );
  // A member with nothing left here has no chip to let go of: its filter goes with it.
  const member = members.some((one) => one.member.id === picked) ? picked : null;
  const groups = useMemo(
    () => railOf(tasks ?? [], { goal: goalId, member }),
    [tasks, goalId, member],
  );
  const count = groups.reduce((sum, group) => sum + group.count, 0);
  const closedCount = goalId === null ? null : (goal?.counts.closed ?? 0);

  const kept = useKeptScroll(`${project.id}:rail:${goalId ?? 'all'}`);
  const edges = useScrollEdges('y');
  const scroller = useRef<HTMLDivElement | null>(null);
  const scrollRef = useCallback(
    (element: HTMLDivElement | null) => {
      scroller.current = element;
      const forget = kept(element);
      const unmark = edges(element);
      return () => {
        forget?.();
        unmark?.();
      };
    },
    [kept, edges],
  );

  let body: React.ReactNode;
  if (!tasks && error) {
    body = (
      <LoadProblem
        error={error}
        title={t('crew.rail.loadFailed')}
        onRetry={() => void refetch()}
        isCompact
      />
    );
  } else if (!tasks) {
    body = <RailSkeleton label={t('crew.rail.loading')} />;
  } else {
    body = (
      <>
        {count === 0 && (
          <div className={styles.empty}>
            <span className={styles.emptyIcon} aria-hidden="true">
              <ListChecks size={20} strokeWidth={1.7} />
            </span>
            <p className={styles.emptyTitle}>
              {t(closedCount ? 'crew.rail.allDone' : 'crew.rail.empty')}
            </p>
            {!closedCount && (
              <TalkButton
                size="small"
                onPress={() => {
                  if (isDrawer) onClose();
                  requestLeadFocus(goal?.id);
                }}
              >
                {t('crew.rail.tellLead')}
              </TalkButton>
            )}
          </div>
        )}
        <OpenTasks project={project} groups={groups} openTask={openTask} onOpen={onOpen} />
        <ClosedTasks
          project={project}
          goal={goalId}
          member={member}
          count={closedCount}
          openTask={openTask}
          onOpen={onOpen}
        />
      </>
    );
  }

  return (
    <aside className={styles.rail} aria-labelledby={titleId}>
      <div className={styles.head}>
        <h2 id={titleId} className={styles.title}>
          {t('crew.rail.title')}
        </h2>
        <span className={styles.count}>
          <span aria-hidden="true">{tasks ? format.number(count) : '–'}</span>
          {tasks && <span className="visually-hidden">{t('crew.rail.count', { count })}</span>}
        </span>
        <SegmentedControl
          className={styles.scope}
          aria-label={t('crew.rail.scope')}
          value={goal ? scope : 'all'}
          isDisabled={!goal}
          onChange={onScope}
          segments={[
            { id: 'goal', label: t('crew.rail.scopeGoal') },
            { id: 'all', label: t('crew.rail.scopeAll') },
          ]}
        />
        {isDrawer && (
          <IconButton
            label={t('common.close')}
            icon={<X />}
            size="small"
            className={styles.close}
            onPress={onClose}
          />
        )}
      </div>
      {members.length > 1 && (
        <MemberChips
          project={project}
          members={members}
          picked={member}
          onPick={(next) => setPicked(next)}
        />
      )}
      {/* biome-ignore lint/a11y/noStaticElementInteractions: the rows take the keys; this only moves the focus between them. */}
      <div ref={scrollRef} className={styles.scroll} onKeyDown={walk}>
        {body}
      </div>
    </aside>
  );
}

/** Quiet rows in the shape the rail will have while the tasks are read for the first time. */
function RailSkeleton({ label }: { label: string }) {
  return (
    <div className={styles.skeleton} role="status" aria-label={label}>
      {[62, 48, 56, 40].map((width) => (
        <div key={width} className={styles.skelRow} aria-hidden="true">
          <span className={styles.skelFace} />
          <span className={styles.skelLines}>
            <span style={{ width: `${width}%` }} />
            <span style={{ width: `${width - 16}%` }} data-quiet="" />
          </span>
        </div>
      ))}
    </div>
  );
}
