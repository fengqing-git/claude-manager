import { ArrowRight, Plus } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isFinished } from '@/features/team/jobState';
import type {
  HostAgent,
  InstanceView,
  Team,
  TeamActivity,
  TeamGoal,
  TeamJob,
  TeamMember,
  TeamRole,
  TeamWorkerProfile,
  TeamWorkerRest,
  TeamWorkerView,
} from '@/ipc/types';
import type { ListMotionRowProps } from '@/lib/motion/useListMotion';
import { useFormat } from '@/lib/useFormat';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { engineOfAgent, seatProfile } from '../dispatch/defaults';
import { quotaWords } from '../dispatch/words';
import { viewOf, workerKey } from '../model/workers';
import { useArrivals } from '../motion/useArrivals';
import { useFlip } from '../motion/useFlip';
import { LEAD_ROLE, roleName } from '../roles/roleName';
import { clampConcurrency, moved, settingsOf } from '../settings/members/memberModel';
import { useMembersDraft } from '../settings/members/useMembersDraft';
import { RemoveRoleDialog } from '../settings/roles/RemoveRoleDialog';
import { useQueuedTeamChange } from '../settings/teamMutations';
import { AddMemberMenu } from './AddMemberMenu';
import styles from './Lane.module.css';
import { LaneHead } from './LaneHead';
import { LaneNow, LeadNow } from './LaneNow';
import {
  type Candidate,
  effortLevel,
  estimatedUseOf,
  hostedGoals,
  joinVerdict,
  newMember,
  restOf,
  runningJobs,
  runningOf,
  seatChoices,
  seatStateOf,
  slotsOf,
  weeklyUseOf,
} from './lineupModel';
import { type MemberPatch, MemberPopover } from './MemberPopover';
import { SeatCard, type SeatLook } from './SeatCard';
import { moveAmongSeats } from './seatKeys';
import { choiceWords, placeWord, seatLine } from './seatWords';
import { useKnownAgentOptions } from './useKnownAgentOptions';
import { useSeatReorder } from './useSeatReorder';

/**
 * The lane that shows each role now, by `<team>/<role>`: a toast's 「復原」 outlives the lane that
 * raised it (another mode, another team and back), so it puts a member back through this one.
 */
const liveLanes = new Map<string, (member: TeamMember, at: number) => void>();

/** Where `member` goes back among `members`: its old place, or the end; null when it is there. */
function withMemberBack(
  members: readonly TeamMember[],
  member: TeamMember,
  at: number,
): TeamMember[] | null {
  const key = workerKey(member.worker);
  if (members.some((other) => workerKey(other.worker) === key)) return null;
  return members.toSpliced(Math.min(Math.max(at, 0), members.length), 0, member);
}

export interface LaneData {
  instances: readonly InstanceView[] | undefined;
  agents: readonly HostAgent[] | undefined;
  workers: readonly TeamWorkerView[] | undefined;
  jobs: readonly TeamJob[] | undefined;
  goals: readonly TeamGoal[] | undefined;
  activity: readonly TeamActivity[] | undefined;
  /** Who the scheduler rests now (`team.rests`). */
  rests: readonly TeamWorkerRest[] | undefined;
  /** Every worker's strengths and cost; none from a daemon older than dispatch. */
  profiles: readonly TeamWorkerProfile[] | undefined;
  now: number;
}

/**
 * One role as a lane: its head, its members left to right in hand-over order, and what it does
 * now. A member's card opens its settings; dragging a card reorders, and the dock's chips land
 * here. Changes to the members are kept the way the old table kept them: the whole list, the
 * latest change winning, a refused one put back.
 */
export function Lane({
  team,
  role,
  data,
  carried,
  isHighlighted,
  motion,
  onEdit,
  onRegister,
}: {
  team: Team;
  role: TeamRole;
  data: LaneData;
  /** What the dock carries over this lane now. */
  carried: Candidate | null;
  isHighlighted: boolean;
  /** The lane's part in the lanes' own motion: arriving, leaving, moving. */
  motion?: ListMotionRowProps;
  onEdit: () => void;
  /** Hands the dock this lane's way to add a member, the members as they are now. */
  onRegister: (role: string, add: ((candidate: Candidate) => void) | null) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const queue = useQueuedTeamChange();
  const draft = useMembersDraft(team.id, role.id, role.members);
  const { members } = draft;
  const [open, setOpen] = useState<string | null>(null);
  const [isRemoving, setRemoving] = useState(false);
  const seats = useRef(new Map<string, HTMLButtonElement>());
  const anchor = useRef<HTMLElement | null>(null);
  const box = useRef<HTMLOListElement>(null);
  const name = roleName(role, t);
  const isLead = role.id === LEAD_ROLE;
  const total = members.length;
  // The members as the person last changed them, ahead of the next render: a second drop or
  // step before it sees the first.
  const shown = useRef(members);
  shown.current = members;
  const changeNow = (next: readonly TeamMember[]) => {
    shown.current = next;
    draft.changeNow(next);
  };
  const change = (next: readonly TeamMember[]) => {
    shown.current = next;
    draft.change(next);
  };

  const add = (candidate: Candidate) => {
    const verdict = joinVerdict({ id: role.id, members: shown.current }, candidate.worker);
    if (verdict === 'already') {
      announce(t('teamsSettings.lane.dropAlready', { name: candidate.name, role: name }));
      return;
    }
    if (verdict === 'leadTakesAccounts') {
      announce(t('teamsSettings.lane.dropLeadOnly'));
      return;
    }
    changeNow([...shown.current, newMember(candidate)]);
    announce(t('teamsSettings.lane.added', { name: candidate.name, role: name }));
  };
  const memberAgents = members.flatMap((member) => {
    const id = 'agent' in member.worker ? member.worker.agent : null;
    const agent = id ? data.agents?.find((one) => one.id === id) : undefined;
    return agent ? [agent] : [];
  });
  const knownOptions = useKnownAgentOptions(memberAgents);
  const verdict = carried ? joinVerdict({ id: role.id, members }, carried.worker) : null;
  /** The role with its members as they are now, for who may still join. */
  const roleNow = { ...role, members: [...members] };
  const addRef = useRef(add);
  addRef.current = add;
  useEffect(() => {
    onRegister(role.id, (candidate) => addRef.current(candidate));
    return () => onRegister(role.id, null);
  }, [onRegister, role.id]);

  const move = (from: number, to: number) => {
    const now = shown.current;
    const member = now[from];
    if (!member || to < 0 || to >= now.length || from === to) return;
    changeNow(moved(now, from, to));
    announce(t('teamsSettings.members.moved', { name: member.name, position: to + 1, total }));
  };
  const reorder = useSeatReorder({ box, count: total, onMove: move });
  const keys = members.map((member) => workerKey(member.worker));
  // A member joining pops in; a new order, a drop or one leaving glides the rest into place.
  const isNew = useArrivals(keys);
  useFlip(box, keys.join('|'));

  // This lane, while it shows, is where an undo puts a member back: its list is the latest.
  const putBack = useRef<(member: TeamMember, at: number) => void>(() => undefined);
  putBack.current = (member, at) => {
    const next = withMemberBack(shown.current, member, at);
    if (next) changeNow(next);
  };
  const laneKey = `${team.id}/${role.id}`;
  useEffect(() => {
    const put = (member: TeamMember, at: number) => putBack.current(member, at);
    liveLanes.set(laneKey, put);
    return () => {
      if (liveLanes.get(laneKey) === put) liveLanes.delete(laneKey);
    };
  }, [laneKey]);

  const remove = (member: TeamMember) => {
    const key = workerKey(member.worker);
    const at = shown.current.findIndex((other) => workerKey(other.worker) === key);
    const teamId = team.id;
    const roleId = role.id;
    setOpen(null);
    changeNow(shown.current.filter((other) => workerKey(other.worker) !== key));
    showToast({
      title: t('teamsSettings.members.removed', { name: member.name, role: name }),
      action: {
        label: t('teamsSettings.members.undo'),
        // Back where it was among the members as they are now, never a list remembered from
        // before: through the lane showing the role, else from the team as it stands.
        onAction: () => {
          const live = liveLanes.get(`${teamId}/${roleId}`);
          if (live) {
            live(member, at);
            return;
          }
          void queue('teams.setMembers', teamId, (latest) => {
            const now = latest.roles.find((one) => one.id === roleId)?.members;
            const next = now && withMemberBack(now, member, at);
            return next ? { team: latest.id, role: roleId, members: settingsOf(next) } : null;
          });
        },
      },
    });
  };

  const patch = (key: string, change_: MemberPatch, isStep: boolean) => {
    const next = shown.current.map((member) => {
      if (workerKey(member.worker) !== key) return member;
      const merged: TeamMember = { ...member, ...change_ };
      if ('model' in change_ && change_.model === undefined) delete merged.model;
      if ('effort' in change_ && change_.effort === undefined) delete merged.effort;
      if (change_.concurrency !== undefined) {
        merged.concurrency = clampConcurrency(change_.concurrency);
      }
      return merged;
    });
    (isStep ? change : changeNow)(next);
  };

  // Before the next role, never above 監工, as the roles stand when it is sent.
  const moveRole = (offset: -1 | 1) =>
    void queue('teams.moveRole', team.id, (latest) => {
      const from = latest.roles.findIndex((other) => other.id === role.id);
      if (from < 0) return null;
      const target = from + offset;
      if (target < 1 || target >= latest.roles.length) return null;
      const before = offset === -1 ? latest.roles[target]?.id : latest.roles[target + 1]?.id;
      return { team: latest.id, role: role.id, before };
    });

  const unfinished = (data.jobs ?? []).filter(
    (job) => job.place?.team === team.id && job.place.role === role.id && !isFinished(job.state),
  ).length;

  const lookOf = (member: TeamMember): SeatLook => {
    const view = viewOf(data.workers, workerKey(member.worker));
    const agent =
      'agent' in member.worker
        ? data.agents?.find((one) => one.id === (member.worker as { agent: string }).agent)
        : undefined;
    const running = runningOf(member, view, team.id, role.id);
    const rest = restOf(data.rests, member.worker, data.now);
    const state = seatStateOf(view, running, rest);
    const jobs = runningJobs(data.jobs, team.id, role.id, member.worker);
    const hosting = isLead ? hostedGoals(data.goals, team.id, member.worker).length : 0;
    const choices = seatChoices(member, role, agent);
    const engine = agent ? engineOfAgent(agent.kind) : 'claude';
    const profile = seatProfile(
      member.worker,
      data.profiles?.find((one) => workerKey(one.worker) === workerKey(member.worker)),
      { engine, model: agent?.model },
      engine === 'claude' ? choices.model?.value : undefined,
    );
    return {
      profile,
      showsProfile: !isLead,
      state,
      line: seatLine({
        t,
        state,
        view,
        isLead,
        isAgent: 'agent' in member.worker,
        hosting,
        jobs,
        now: data.now,
        locale: format.locale,
        rest,
      }),
      words: choiceWords(
        t,
        choices,
        'agent' in member.worker,
        agent ? knownOptions.get(agent.id) : undefined,
      ),
      level: choices.effort ? effortLevel(choices.effort.value) : 0,
      slots: slotsOf(member.concurrency, running),
      use: weeklyUseOf(view, data.now) ?? estimatedUseOf(view),
      estimate: 'agent' in member.worker ? quotaWords(view?.quota, true, t) : null,
    };
  };

  const dropTarget = carried && verdict && (
    <div className={styles.drop} data-verdict={verdict} aria-hidden="true">
      <Plus className={styles.dropMark} />
      <span className={styles.dropTitle}>
        {verdict === 'ok'
          ? t('teamsSettings.lane.dropHere', { role: name })
          : verdict === 'already'
            ? t('teamsSettings.lane.dropAlready', { name: carried.name, role: name })
            : t('teamsSettings.lane.dropLeadOnly')}
      </span>
      <span className={styles.dropWho}>
        {'agent' in carried.worker
          ? t('teamsSettings.lane.dropAgent', { name: carried.name, place: placeWord(t) })
          : t('teamsSettings.lane.dropAccount', { name: carried.name })}
      </span>
    </div>
  );

  return (
    <section
      className={styles.lane}
      data-lane-drop={role.id}
      data-over={verdict ?? undefined}
      data-highlight={isHighlighted || undefined}
      aria-label={name}
      {...motion}
    >
      <LaneHead
        team={team}
        role={role}
        onEdit={onEdit}
        onMove={moveRole}
        onRemove={() => setRemoving(true)}
      />
      <div className={styles.seats}>
        {total > 0 && (
          <ol
            ref={box}
            className={styles.order}
            aria-label={t('teamsSettings.lane.membersLabel', { role: name })}
            onKeyDown={(event) => {
              if (!reorder.drag) moveAmongSeats(event, '[data-seat]');
            }}
          >
            {members.map((member, index) => {
              const key = workerKey(member.worker);
              const look = lookOf(member);
              const isDragged = reorder.drag?.from === index;
              return (
                <li key={key} className={styles.item} data-arrived={isNew(key) || undefined}>
                  {index > 0 && (
                    <span className={styles.relay} data-flip={`${key}:relay`} aria-hidden="true">
                      <ArrowRight />
                    </span>
                  )}
                  <SeatCard
                    ref={(element) => {
                      if (element) seats.current.set(key, element);
                      else seats.current.delete(key);
                    }}
                    flipKey={key}
                    member={member}
                    position={index + 1}
                    look={look}
                    instances={data.instances}
                    agents={data.agents}
                    isSelected={open === key}
                    isLifted={isDragged}
                    offset={
                      isDragged && reorder.drag ? { x: reorder.drag.dx, y: reorder.drag.dy } : null
                    }
                    onOpen={() => {
                      if (!reorder.takeClick()) return;
                      anchor.current = seats.current.get(key) ?? null;
                      setOpen(key);
                    }}
                    onPointerDown={reorder.start(index)}
                  />
                  {open === key && (
                    <MemberPopover
                      team={team}
                      role={role}
                      member={member}
                      rest={restOf(data.rests, member.worker, data.now) ?? undefined}
                      position={index + 1}
                      total={total}
                      view={viewOf(data.workers, key)}
                      agent={
                        'agent' in member.worker
                          ? data.agents?.find(
                              (one) => one.id === (member.worker as { agent: string }).agent,
                            )
                          : undefined
                      }
                      state={look.state}
                      profile={look.profile}
                      storedProfile={data.profiles?.find((one) => workerKey(one.worker) === key)}
                      instances={data.instances}
                      agents={data.agents}
                      triggerRef={anchor}
                      isOpen
                      onOpenChange={(isOpen) => {
                        if (!isOpen) setOpen(null);
                      }}
                      onPatch={(change_, isStep) => patch(key, change_, isStep === true)}
                      onMove={(offset) => move(index, index + offset)}
                      onRemove={() => remove(member)}
                    />
                  )}
                </li>
              );
            })}
            {reorder.drag?.bar && (
              <li
                className={styles.bar}
                aria-hidden="true"
                style={{
                  left: reorder.drag.bar.left,
                  top: reorder.drag.bar.top,
                  height: reorder.drag.bar.height,
                }}
              />
            )}
          </ol>
        )}
        {dropTarget ??
          (total === 0 ? (
            <AddMemberMenu
              role={roleNow}
              instances={data.instances}
              agents={data.agents}
              onAdd={add}
              triggerClassName={styles.empty}
              triggerLabel={t('teamsSettings.lane.add', { role: name })}
            >
              <Plus className={styles.dropMark} aria-hidden="true" />
              <span className={styles.emptyText}>{t('teamsSettings.lane.emptyDrop')}</span>
            </AddMemberMenu>
          ) : (
            <AddMemberMenu
              role={roleNow}
              instances={data.instances}
              agents={data.agents}
              onAdd={add}
            />
          ))}
      </div>
      <div className={styles.nowCell}>
        {total === 0 ? (
          <div className={styles.nobody}>
            <span className={styles.nobodyTitle}>{t('teamsSettings.lane.emptyTitle')}</span>
            <span className={styles.nobodyBody}>
              {t(isLead ? 'teamsSettings.lane.emptyLead' : 'teamsSettings.lane.emptyBody', {
                role: name,
              })}
            </span>
          </div>
        ) : isLead ? (
          <LeadNow team={team.id} goals={data.goals} />
        ) : (
          <LaneNow
            team={team.id}
            role={role.id}
            roleName={name}
            jobs={data.jobs}
            activity={data.activity}
            now={data.now}
          />
        )}
      </div>
      <RemoveRoleDialog
        team={team}
        role={role}
        unfinished={unfinished}
        isOpen={isRemoving}
        onOpenChange={setRemoving}
        onRemoved={() => undefined}
      />
    </section>
  );
}
