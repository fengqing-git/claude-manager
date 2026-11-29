import { useSearch } from '@tanstack/react-router';
import { Plus } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useHostAgents, useInstances, useTeamJobs, useTeamRests } from '@/ipc/queries';
import { useTeamActivity, useTeamGoals, useTeamProfiles, useTeamWorkers } from '@/ipc/teamsQueries';
import type { Team } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useNow } from '@/lib/useFormat';
import { keptScrollerOf, releaseKeptScroll, useKeptScroll } from '../motion/keptScroll';
import { roleOf } from '../roles/roleName';
import { RoleEditorSheet } from '../settings/editor/RoleEditorSheet';
import { useTeamsNav } from '../useTeamsNav';
import { Dock } from './Dock';
import { Lane, type LaneData } from './Lane';
import styles from './LineupTab.module.css';
import type { Candidate } from './lineupModel';
import { SeatFace } from './SeatFace';
import { useDockDrag } from './useDockDrag';

type Editing = { kind: 'new' } | { kind: 'edit'; role: string } | null;

/** How long a role named in the address stays lit. */
const LIT_MS = 1600;

/** Smooth unless the person asked for less motion. */
function scrollBehavior(): ScrollBehavior {
  return window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth';
}

/** One plain face for every state: on the cards only the ring tells how a member stands. */
const LEGEND_FACE = 'var(--teams-text-4)';
const LEGEND = ['working', 'idle', 'resting', 'paused'] as const;

/**
 * A role named in the address (`role=`), from an old link or another view: brought into view and
 * briefly lit, once. The address lets go of it when the light fades, so later changes to the
 * team never scroll back to it.
 */
function useShownRole(team: Team) {
  const search = useSearch({ strict: false }) as Record<string, unknown>;
  const go = useTeamsNav();
  const wanted = typeof search.role === 'string' ? search.role : undefined;
  const isKnown = wanted !== undefined && team.roles.some((role) => role.id === wanted);
  const [lit, setLit] = useState<string | null>(null);
  useEffect(() => {
    if (!wanted || !isKnown) return;
    const lane = document.querySelector<HTMLElement>(`[data-lane-drop="${CSS.escape(wanted)}"]`);
    releaseKeptScroll(keptScrollerOf(lane));
    lane?.scrollIntoView?.({ block: 'center', behavior: scrollBehavior() });
    setLit(wanted);
  }, [wanted, isKnown]);
  useEffect(() => {
    if (!lit) return;
    const timer = window.setTimeout(() => {
      setLit(null);
      go({ role: undefined });
    }, LIT_MS);
    return () => window.clearTimeout(timer);
  }, [lit, go]);
  return lit;
}

/**
 * 陣容 (v3「泳道」): each role a lane — the role, its members in hand-over order, what it does now
 * — with live state and settings on the same screen. A member's card opens its settings; the
 * dock at the foot holds every account and agent, to drag onto a lane.
 */
export function LineupTab({ team }: { team: Team }) {
  const { t } = useTranslation();
  const now = useNow(30_000);
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  const { data: workers } = useTeamWorkers();
  const { data: jobs } = useTeamJobs();
  const { data: goals } = useTeamGoals(team.id);
  const { data: activity } = useTeamActivity(team.id);
  const { data: rests } = useTeamRests();
  const { data: profiles } = useTeamProfiles(team.dispatch !== undefined);
  const [editing, setEditing] = useState<Editing>(null);
  const lit = useShownRole(team);
  const adders = useRef(new Map<string, (candidate: Candidate) => void>());
  const register = useCallback((role: string, add: ((candidate: Candidate) => void) | null) => {
    if (add) adders.current.set(role, add);
    else adders.current.delete(role);
  }, []);
  // The lane decides, from its members as they are now, and says what happened either way.
  const join = (roleId: string, candidate: Candidate) => adders.current.get(roleId)?.(candidate);
  const dock = useDockDrag(join);
  // A role added or removed opens or folds its lane; a moved one glides to its place.
  const lanes = useListMotion(team.roles, (role) => role.id);
  // Coming back to 陣容, or to this team, finds the lanes where they were left.
  const keepScroll = useKeptScroll(`${team.id}:lineup`);

  const data: LaneData = {
    instances,
    agents,
    workers,
    jobs,
    goals,
    activity: activity?.entries,
    rests,
    profiles,
    now,
  };
  const edited = editing?.kind === 'edit' ? roleOf(team, editing.role) : undefined;

  return (
    <div className={styles.page} data-dragging={dock.drag ? '' : undefined}>
      <header className={styles.head}>
        <div className={styles.titles}>
          <h2 className={styles.title}>{t('teamsSettings.lineup.title')}</h2>
          <p className={styles.intro}>{t('teamsSettings.lineup.intro')}</p>
        </div>
        <div className={styles.side}>
          <ul className={styles.legend} aria-label={t('teamsSettings.lineup.legend.label')}>
            {LEGEND.map((state) => (
              <li key={state} className={styles.legendItem}>
                <SeatFace
                  worker={null}
                  name=""
                  instances={undefined}
                  agents={undefined}
                  state={state}
                  size="legend"
                  fill={LEGEND_FACE}
                />
                {t(`teamsSettings.lineup.legend.${state}`)}
              </li>
            ))}
            <li className={styles.legendItem}>
              <span className={styles.usage} aria-hidden="true" />
              {t('teamsSettings.lineup.legend.usage')}
            </li>
          </ul>
          <Button className={styles.addRole} onPress={() => setEditing({ kind: 'new' })}>
            <Plus aria-hidden="true" />
            {t('teamsSettings.lineup.addRole')}
          </Button>
        </div>
      </header>

      <div className={styles.columns} aria-hidden="true">
        <span>{t('teamsSettings.lineup.columns.role')}</span>
        <span>{t('teamsSettings.lineup.columns.members')}</span>
        <span>{t('teamsSettings.lineup.columns.now')}</span>
      </div>

      <div ref={keepScroll} className={styles.lanes} {...lanes.listProps}>
        {lanes.entries.map(({ item: role, key, isExiting }) => (
          <Lane
            key={key}
            team={team}
            role={role}
            data={data}
            carried={!isExiting && dock.drag?.over === role.id ? dock.drag.candidate : null}
            isHighlighted={lit === role.id}
            motion={lanes.rowProps({ item: role, key, isExiting })}
            onEdit={() => setEditing({ kind: 'edit', role: role.id })}
            onRegister={register}
          />
        ))}
      </div>

      <Dock
        team={team}
        data={data}
        instances={instances}
        agents={agents}
        drag={dock.drag}
        ghostRef={dock.ghost}
        onPointerDown={dock.start}
        takeClick={dock.takeClick}
        onJoin={join}
      />

      {editing && (
        <RoleEditorSheet
          team={team}
          role={edited}
          isOpen
          onOpenChange={(isOpen) => {
            if (!isOpen) setEditing(null);
          }}
          onCreated={(created) => {
            window.setTimeout(() => {
              const lane = document.querySelector<HTMLElement>(
                `[data-lane-drop="${CSS.escape(created)}"]`,
              );
              releaseKeptScroll(keptScrollerOf(lane));
              lane?.scrollIntoView?.({ block: 'center', behavior: scrollBehavior() });
            }, 80);
          }}
        />
      )}
    </div>
  );
}
