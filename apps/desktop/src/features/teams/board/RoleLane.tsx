import { type CSSProperties, memo, useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { Team, TeamJob, TeamMemberName, TeamWorkerView } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat } from '@/lib/useFormat';
import { areaHolders } from '../dispatch/words';
import type { Lane } from '../model/lanes';
import { viewOf, workerKey, workerTone } from '../model/workers';
import { useKeptScroll } from '../motion/keptScroll';
import { MemberFace } from '../people/MemberFace';
import { HeldNotice, heldMembers } from '../roles/HeldNotice';
import { RoleAvatar } from '../roles/RoleAvatar';
import { roleInks, roleName } from '../roles/roleName';
import styles from './BoardTab.module.css';
import { useScrollEdges } from './scrollEdges';
import { TaskCard } from './TaskCard';

/** Cards a lane draws at first and adds each time more are asked for. */
export const LANE_PAGE = 40;

/**
 * The title a card's who-line names: the first task it waits for, or, held by an area lock, the
 * earliest started holder whose title is known.
 */
function firstWaitedTitle(job: TeamJob, titles: ReadonlyMap<string, string>): string | undefined {
  const waiting = job.waiting;
  if (waiting?.reason === 'dependencies') {
    const first = waiting.jobs?.[0];
    return first ? titles.get(first) : undefined;
  }
  if (waiting?.reason === 'area_locked') {
    return areaHolders(waiting, (id) => titles.get(id)).named?.title;
  }
  return undefined;
}

/** One role's lane: who is in it and how many places they have taken, then its tasks. */
export const RoleLane = memo(function RoleLane({
  lane,
  team,
  workers,
  previous,
  titles,
  isNew,
  onOpen,
}: {
  lane: Lane;
  team: Team;
  workers: readonly TeamWorkerView[] | undefined;
  /** Who had each task before it changed hands last. */
  previous: ReadonlyMap<string, TeamMemberName>;
  /** Every task's title, by id. */
  titles: ReadonlyMap<string, string>;
  /** The lane joined the board after it first showed. */
  isNew: boolean;
  onOpen: (job: string) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const [limit, setLimit] = useState(LANE_PAGE);
  const [focusAt, setFocusAt] = useState<number | null>(null);
  const cards = useRef<HTMLUListElement | null>(null);
  const kept = useKeptScroll(`${team.id}:board:${lane.role.id}`);
  const edges = useScrollEdges('y');
  const cardsRef = useCallback(
    (element: HTMLUListElement | null) => {
      cards.current = element;
      const forget = kept(element);
      const unmark = edges(element);
      return () => {
        forget?.();
        unmark?.();
      };
    },
    [kept, edges],
  );
  useEffect(() => {
    if (focusAt === null) return;
    cards.current?.children[focusAt]?.querySelector<HTMLElement>('[data-card-open]')?.focus();
    setFocusAt(null);
  }, [focusAt]);
  const drawn = lane.jobs.slice(0, limit);
  const motion = useListMotion(drawn, (job) => job.id);
  const held = heldMembers(lane.role, workers);
  const more = lane.jobs.length - drawn.length;
  const { role } = lane;
  const name = roleName(role, t);
  const members = role.members;
  const slots = t('teams.board.slots', { running: lane.running, capacity: lane.capacity });
  return (
    <section
      className={styles.lane}
      aria-label={name}
      data-flip={lane.role.id}
      data-arrived={isNew || undefined}
      data-busy={lane.isBusy || undefined}
      style={roleInks(role) as CSSProperties}
    >
      <header className={styles.laneHead}>
        <div className={styles.laneTitle}>
          <RoleAvatar team={team.id} role={role} size="medium" />
          <h3 className={styles.laneName}>{name}</h3>
          <span className={styles.laneCount}>
            {t('teams.board.tasks', { count: lane.jobs.length })}
          </span>
        </div>
        <div className={styles.members}>
          {members.length === 0 ? (
            <span className={styles.laneMeta}>{t('teams.board.noMembers')}</span>
          ) : (
            <>
              <span className={styles.faces} aria-hidden="true">
                {members.map((member) => {
                  const view = viewOf(workers, workerKey(member.worker));
                  const tone = view ? workerTone(view.state) : 'idle';
                  return (
                    <MemberFace
                      key={workerKey(member.worker)}
                      worker={member.worker}
                      name={member.name}
                      size="small"
                      tone={
                        member.running > 0
                          ? 'working'
                          : tone === 'waiting' || tone === 'problem'
                            ? tone
                            : undefined
                      }
                      isFaint={tone === 'problem'}
                    />
                  );
                })}
              </span>
              <span className={styles.laneMeta}>
                {members.length === 1
                  ? t('teams.board.oneMember', { name: members[0]?.name ?? '', slots })
                  : slots}
              </span>
              <span className="visually-hidden">
                {t('teams.board.membersLabel', {
                  names: format.list(members.map((member) => member.name)),
                })}
              </span>
            </>
          )}
        </div>
      </header>
      {held.length > 0 && (
        <HeldNotice
          role={role}
          held={held.length === 1 ? (held[0] ?? null) : null}
          variant="lane"
        />
      )}
      {motion.entries.length === 0 ? (
        <p className={styles.laneEmpty}>{t('teams.board.emptyLane')}</p>
      ) : (
        <>
          <ul ref={cardsRef} className={styles.cards} {...motion.listProps}>
            {motion.entries.map((entry) => (
              <li key={entry.key} {...motion.rowProps(entry)}>
                <TaskCard
                  job={entry.item}
                  team={team}
                  previous={previous.get(entry.key)}
                  waitsFor={firstWaitedTitle(entry.item, titles)}
                  onOpen={onOpen}
                />
              </li>
            ))}
          </ul>
          {more > 0 && (
            <button
              type="button"
              className={styles.laneMore}
              onClick={() => {
                setFocusAt(drawn.length);
                setLimit(limit + LANE_PAGE);
              }}
            >
              {t('teams.board.showMore', { left: more })}
            </button>
          )}
        </>
      )}
    </section>
  );
});
