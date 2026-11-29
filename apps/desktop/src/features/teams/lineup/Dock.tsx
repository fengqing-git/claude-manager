import type { CSSProperties, PointerEvent, RefObject } from 'react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { Focusable } from 'react-aria-components';
import { createPortal } from 'react-dom';
import { useTranslation } from 'react-i18next';
import type { HostAgent, InstanceView, Team } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Tooltip } from '@/ui/Tooltip';
import { viewOf, workerKey } from '../model/workers';
import { colorOf, roleName } from '../roles/roleName';
import styles from './Dock.module.css';
import type { LaneData } from './Lane';
import {
  type Candidate,
  joinVerdict,
  restOf,
  rolesOf,
  seatStateOf,
  teamJobsOf,
} from './lineupModel';
import { PlainItem, PlainMenu, PlainSection } from './PlainMenu';
import { SeatFace } from './SeatFace';
import { moveAmongSeats } from './seatKeys';
import { seatLine } from './seatWords';
import type { DockDrag } from './useDockDrag';

type DockData = Pick<LaneData, 'workers' | 'jobs' | 'rests' | 'now'>;

/** What a chip's hover says: its whole name, how it stands or what it does here, its roles. */
function ChipPreview({
  team,
  candidate,
  data,
  roles,
}: {
  team: Team;
  candidate: Candidate;
  data: DockData;
  roles: readonly string[];
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const view = viewOf(data.workers, workerKey(candidate.worker));
  const rest = restOf(data.rests, candidate.worker, data.now);
  const jobs = teamJobsOf(data.jobs, team.id, candidate.worker);
  const state = seatStateOf(view, jobs.length, rest);
  const line = seatLine({
    t,
    state,
    view,
    isLead: false,
    isAgent: 'agent' in candidate.worker,
    hosting: 0,
    jobs,
    now: data.now,
    locale: format.locale,
    rest,
  });
  return (
    <span className={styles.preview}>
      <span className={styles.previewName}>{candidate.name}</span>
      <span className={styles.previewLine}>{line.full ?? line.text}</span>
      <span className={styles.previewRoles}>
        {roles.length > 0
          ? t('teamsSettings.dock.previewRoles', { roles: format.list(roles) })
          : t('teamsSettings.dock.notYet')}
      </span>
    </span>
  );
}

function Chip({
  team,
  candidate,
  data,
  instances,
  agents,
  isLifted,
  onPointerDown,
  takeClick,
  onJoin,
}: {
  team: Team;
  candidate: Candidate;
  data: DockData;
  instances: readonly InstanceView[] | undefined;
  agents: readonly HostAgent[] | undefined;
  isLifted: boolean;
  onPointerDown: (event: PointerEvent<HTMLElement>) => void;
  takeClick: () => boolean;
  onJoin: (role: string, candidate: Candidate) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const [isOpen, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const roles = rolesOf(team, candidate.worker);
  const names = roles.map((role) => roleName(role, t));
  const label =
    roles.length > 0
      ? t('teamsSettings.dock.chip', { name: candidate.name, roles: format.list(names) })
      : t('teamsSettings.dock.chipNone', { name: candidate.name });
  return (
    <>
      <Tooltip
        content={<ChipPreview team={team} candidate={candidate} data={data} roles={names} />}
        placement="top"
        // Not while it is carried or its menu is open: the preview would sit on what moves.
        isDisabled={isLifted || isOpen}
      >
        <Focusable>
          <button
            ref={trigger}
            type="button"
            className={styles.chip}
            data-chip=""
            data-lifted={isLifted || undefined}
            onKeyDown={(event) => {
              if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') {
                moveAmongSeats(event, '[data-chip]', event.currentTarget.parentElement);
              }
            }}
            aria-label={label}
            aria-description={t('teamsSettings.dock.chipHint')}
            aria-haspopup="menu"
            aria-expanded={isOpen}
            onPointerDown={onPointerDown}
            onClick={() => {
              // A drag that just ended lands on a lane; only a plain press opens the menu.
              if (takeClick()) setOpen(true);
            }}
          >
            <SeatFace
              worker={candidate.worker}
              name={candidate.name}
              instances={instances}
              agents={agents}
              size="medium"
              className={styles.face}
            />
            <span className={styles.words}>
              <span className={styles.name}>{candidate.name}</span>
              {roles.length > 0 ? (
                <span className={styles.dots} aria-hidden="true">
                  {roles.map((role) => (
                    <i
                      key={role.id}
                      style={{ background: `var(--team-color-${colorOf(role)}-ink)` }}
                    />
                  ))}
                </span>
              ) : (
                <span className={styles.none}>{t('teamsSettings.dock.notYet')}</span>
              )}
            </span>
          </button>
        </Focusable>
      </Tooltip>
      <PlainMenu
        triggerRef={trigger}
        isOpen={isOpen}
        onOpenChange={setOpen}
        autoFocus="first"
        aria-label={t('teamsSettings.dock.addTo', { name: candidate.name })}
        placement="top start"
        onAction={(key) => {
          setOpen(false);
          onJoin(String(key), candidate);
        }}
        disabledKeys={team.roles
          .filter((role) => joinVerdict(role, candidate.worker) !== 'ok')
          .map((role) => role.id)}
      >
        <PlainSection title={t('teamsSettings.dock.menuTitle', { name: candidate.name })}>
          {team.roles.map((role) => (
            <PlainItem key={role.id} id={role.id} textValue={roleName(role, t)}>
              {joinVerdict(role, candidate.worker) === 'already'
                ? t('teamsSettings.dock.alreadyIn', { role: roleName(role, t) })
                : roleName(role, t)}
            </PlainItem>
          ))}
        </PlainSection>
      </PlainMenu>
    </>
  );
}

/** How long the carried chip stays small after leaving a lane: the gaps between lanes are not a way out. */
const COMPACT_HOLD_MS = 160;

/** Whether the carried chip shows as its face: over a lane, and a moment after. */
function useCompactOver(drag: DockDrag | null): boolean {
  const [isCompact, setCompact] = useState(false);
  const isOver = Boolean(drag?.over);
  const isCarried = drag !== null;
  useEffect(() => {
    if (!isCarried) {
      setCompact(false);
      return;
    }
    if (isOver) {
      setCompact(true);
      return;
    }
    const timer = window.setTimeout(() => setCompact(false), COMPACT_HOLD_MS);
    return () => window.clearTimeout(timer);
  }, [isCarried, isOver]);
  return isCompact;
}

/**
 * Marks a sideways scroller with what it hides (`data-more="start end"`), so its edges fade
 * where there is more to see.
 */
function useScrollEdges() {
  return useCallback((element: HTMLElement | null) => {
    if (!element) return;
    const mark = () => {
      const start = element.scrollLeft > 1;
      const end = element.scrollLeft + element.clientWidth < element.scrollWidth - 1;
      const value = [start && 'start', end && 'end'].filter(Boolean).join(' ');
      if (value) element.dataset.more = value;
      else delete element.dataset.more;
    };
    mark();
    const grows = typeof ResizeObserver === 'function' ? new ResizeObserver(mark) : null;
    grows?.observe(element);
    element.addEventListener('scroll', mark, { passive: true });
    return () => {
      grows?.disconnect();
      element.removeEventListener('scroll', mark);
    };
  }, []);
}

/**
 * The dock along the page's foot: every account and every agent on this computer, each with
 * small marks in the colors of the roles it sits in here. Drag one onto a lane to add it, or
 * press it to pick a role; the same one may sit in several roles, each with its own settings.
 */
export function Dock({
  team,
  data,
  instances,
  agents,
  drag,
  ghostRef,
  onPointerDown,
  takeClick,
  onJoin,
}: {
  team: Team;
  data: DockData;
  instances: readonly InstanceView[] | undefined;
  agents: readonly HostAgent[] | undefined;
  drag: DockDrag | null;
  /** The lifted chip, which the drag moves itself. */
  ghostRef: RefObject<HTMLElement | null>;
  onPointerDown: (candidate: Candidate) => (event: PointerEvent<HTMLElement>) => void;
  takeClick: () => boolean;
  onJoin: (role: string, candidate: Candidate) => void;
}) {
  const { t } = useTranslation();
  const candidates: Candidate[] = [
    ...(instances ?? []).map((view) => ({
      worker: { account: view.instance.id },
      name: view.instance.name,
    })),
    ...(agents ?? []).map((agent) => ({ worker: { agent: agent.id }, name: agent.name })),
  ];
  const dragged = drag ? workerKey(drag.candidate.worker) : null;
  const edges = useScrollEdges();
  const isCompact = useCompactOver(drag);
  return (
    <section className={styles.dock} aria-label={t('teamsSettings.dock.title')}>
      <div className={styles.intro}>
        <span className={styles.title}>{t('teamsSettings.dock.title')}</span>
        <span className={styles.hint}>{t('teamsSettings.dock.hint')}</span>
      </div>
      <div ref={edges} className={styles.chips}>
        {candidates.map((candidate) => {
          const key = workerKey(candidate.worker);
          return (
            <Chip
              key={key}
              team={team}
              candidate={candidate}
              data={data}
              instances={instances}
              agents={agents}
              isLifted={dragged === key}
              onPointerDown={onPointerDown(candidate)}
              takeClick={takeClick}
              onJoin={onJoin}
            />
          );
        })}
      </div>
      {drag &&
        createPortal(
          <div
            ref={(element) => {
              ghostRef.current = element;
            }}
            className={styles.ghost}
            // Over a lane it shrinks to its face beside the pointer: the lane says what a drop does.
            data-over={isCompact ? '' : undefined}
            style={
              {
                '--_x': `${drag.x - drag.grabX}px`,
                '--_y': `${drag.y - drag.grabY}px`,
                '--_gx': `${drag.grabX}px`,
                '--_gy': `${drag.grabY}px`,
              } as CSSProperties
            }
            aria-hidden="true"
          >
            <div className={styles.ghostChip}>
              <SeatFace
                worker={drag.candidate.worker}
                name={drag.candidate.name}
                instances={instances}
                agents={agents}
                size="medium"
                className={styles.face}
              />
              <span className={styles.words}>
                <span className={styles.name}>{drag.candidate.name}</span>
              </span>
            </div>
          </div>,
          document.body,
        )}
    </section>
  );
}
