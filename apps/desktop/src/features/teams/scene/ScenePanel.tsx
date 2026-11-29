import { ArrowRight, SlidersHorizontal } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { useTeamJobs } from '@/ipc/queries';
import { useTeamActivity, useTeamGoals, useTeamWorkers } from '@/ipc/teamsQueries';
import type { Team } from '@/ipc/types';
import { joinedCjk } from '@/lib/format';
import { Collapse } from '@/lib/motion/Collapse';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat, useNow } from '@/lib/useFormat';
import { TalkButton } from '../chat/TalkButton';
import { MemberFace } from '../people/MemberFace';
import { RoleAvatar } from '../roles/RoleAvatar';
import { roleName } from '../roles/roleName';
import { useTeamsNav } from '../useTeamsNav';
import { stateWord, useWhen } from '../words';
import styles from './ScenePanel.module.css';
import {
  minutesSince,
  type SceneChip,
  type SceneHandover,
  type SceneRow,
  type SceneTask,
  sceneRows,
} from './sceneModel';

const taskKey = (task: SceneTask) => task.job.id;
const handoverKey = (move: SceneHandover) => `${move.from}-${move.to}`;

/**
 * 現場: what every role of the team does now, 監工 first: who its members are and how each
 * stands, the tasks that run and for how long. A member opens its live view; a role with no one
 * in it leads to 陣容.
 */
export function ScenePanel({ team }: { team: Team }) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const titleId = useId();
  const { data: views } = useTeamWorkers();
  const { data: jobs } = useTeamJobs();
  const { data: goals } = useTeamGoals(team.id);
  const { data: activity } = useTeamActivity(team.id);
  const rows = sceneRows(team, views, jobs ?? [], goals, activity?.entries);
  // What is read late was there already: it shows without arriving, and no count says 0 first.
  const read = {
    counts: jobs !== undefined && goals !== undefined,
    tasks: jobs !== undefined,
    handovers: activity !== undefined,
  };
  return (
    <aside className={styles.scene} aria-labelledby={titleId}>
      <div className={styles.head}>
        <h2 id={titleId} className={styles.title}>
          {t('teams.scene.title')}
        </h2>
        <span className={styles.hint}>{t('teams.scene.hint')}</span>
      </div>
      <ul className={styles.rows}>
        {rows.map((row) => (
          <SceneRole key={row.role.id} team={team} row={row} read={read} />
        ))}
      </ul>
      <TalkButton
        className={styles.lineup}
        icon={<SlidersHorizontal size={14} strokeWidth={1.7} aria-hidden="true" />}
        onPress={() => go({ tab: 'lineup' })}
      >
        {t('teams.scene.lineup')}
      </TalkButton>
    </aside>
  );
}

/**
 * One role in 現場. Tasks that start and hand-overs that begin come in gently, and those that
 * end fold away, so the rows below move rather than jump.
 */
function SceneRole({
  team,
  row,
  read,
}: {
  team: Team;
  row: SceneRow;
  read: { counts: boolean; tasks: boolean; handovers: boolean };
}) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const now = useNow(30_000);
  const tasks = useListMotion(read.tasks ? row.tasks : undefined, taskKey);
  const handovers = useListMotion(read.handovers ? row.handovers : undefined, handoverKey);
  const name = roleName(row.role, t);
  const { count } = row;
  let words: string;
  if (count.kind === 'leading') words = t('teams.scene.leading', { count: count.goals });
  else if (count.kind === 'noMembers') words = t('teams.scene.noMembers');
  else {
    const parts = [
      count.running > 0 ? t('teams.scene.running', { count: count.running }) : null,
      count.queued > 0 ? t('teams.scene.queued', { count: count.queued }) : null,
    ].filter(Boolean);
    words = parts.length > 0 ? parts.join(' · ') : t('teams.scene.noTasks');
  }
  const headingId = useId();
  return (
    <li className={styles.mini} aria-labelledby={headingId}>
      <RoleAvatar team={team.id} role={row.role} size="small" />
      <div className={styles.body}>
        <div className={styles.roleHead}>
          <h3 id={headingId} className={styles.roleName}>
            {name}
          </h3>
          {/* Counts read before the tasks are would say 0: they wait for them. */}
          <span className={styles.roleWords}>{read.counts ? words : null}</span>
        </div>
        {row.chips.length > 0 && (
          <ul className={styles.faces}>
            {row.chips.map((chip) => (
              <li key={chip.key}>
                <Chip chip={chip} />
              </li>
            ))}
          </ul>
        )}
        {count.kind === 'noMembers' && (
          <TalkButton
            variant="link"
            className={styles.add}
            aria-label={joinedCjk(t('teams.scene.addMemberTo', { role: name }))}
            onPress={() => go({ tab: 'lineup', role: row.role.id })}
          >
            {t('teams.scene.addMember')}
          </TalkButton>
        )}
        {read.tasks && (
          <Collapse isOpen={tasks.entries.length > 0} gap="8px">
            <ul className={styles.tasks} {...tasks.listProps}>
              {tasks.entries.map((entry) => {
                const task = entry.item;
                const minutes = t('teams.scene.minutes', {
                  count: minutesSince(task.since, now),
                });
                return (
                  <li key={entry.key} {...tasks.rowProps(entry)}>
                    <button
                      type="button"
                      className={styles.task}
                      aria-label={t('teams.scene.taskLabel', {
                        title: task.job.title,
                        name: task.name,
                        minutes,
                      })}
                      onClick={() => go({ job: task.job.id }, { push: true })}
                    >
                      <span className={styles.dot} aria-hidden="true" />
                      <span className={styles.taskText}>
                        {task.name ? `${task.name} · ${task.job.title}` : task.job.title}
                      </span>
                      <span className={styles.minutes}>{minutes}</span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </Collapse>
        )}
        {read.handovers && (
          <Collapse isOpen={handovers.entries.length > 0} gap="8px">
            <ul className={styles.handovers} {...handovers.listProps}>
              {handovers.entries.map((entry) => (
                <li key={entry.key} className={styles.handover} {...handovers.rowProps(entry)}>
                  <ArrowRight size={12} strokeWidth={2} aria-hidden="true" />
                  <span className={styles.taskText}>
                    {entry.item.isPaused
                      ? t('teams.scene.handoverPaused', {
                          from: entry.item.from,
                          to: entry.item.to,
                        })
                      : t('teams.scene.handover', { from: entry.item.from, to: entry.item.to })}
                  </span>
                </li>
              ))}
            </ul>
          </Collapse>
        )}
      </div>
    </li>
  );
}

function Chip({ chip }: { chip: SceneChip }) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const when = useUntil();
  const until = chip.until ? when(chip.until) : null;
  let label: string;
  let tail: string | null = null;
  switch (chip.state) {
    case 'working':
      label = t('teams.scene.chip.working', { name: chip.name });
      break;
    case 'resting':
      label = until
        ? t('teams.scene.chip.resting', { name: chip.name, time: until })
        : t('teams.scene.chip.restingNoTime', { name: chip.name });
      tail = until;
      break;
    case 'paused':
      label = t('teams.scene.chip.paused', { name: chip.name });
      tail = t('teams.scene.paused');
      break;
    case 'problem': {
      const state = chip.workerState ? stateWord(chip.workerState, t) : '';
      label = t('teams.scene.chip.problem', { name: chip.name, state });
      tail = state || null;
      break;
    }
    case 'idle':
      label = t('teams.scene.chip.idle', { name: chip.name });
      break;
  }
  const tone =
    chip.state === 'working'
      ? 'working'
      : chip.state === 'resting'
        ? 'waiting'
        : chip.state === 'problem'
          ? 'problem'
          : undefined;
  return (
    <button
      type="button"
      className={styles.chip}
      data-state={chip.state}
      aria-label={label}
      onClick={() => go({ who: chip.key }, { push: true })}
    >
      <MemberFace
        worker={chip.worker}
        name={chip.name}
        size="small"
        tone={tone}
        isFaint={chip.state === 'paused'}
        className={styles.face}
      />
      <span className={styles.chipName}>{chip.name}</span>
      {tail && (
        <>
          <span className={styles.chipSep} aria-hidden="true">
            ·
          </span>
          <span className={styles.chipTail}>{tail}</span>
        </>
      )}
    </button>
  );
}

/** When a member comes back: the time today, else the date. */
function useUntil() {
  const when = useWhen();
  const format = useFormat();
  return (at: string): string => {
    const date = new Date(at);
    if (date.toDateString() === new Date().toDateString()) return when.clock(at);
    return new Intl.DateTimeFormat(format.locale, { month: 'numeric', day: 'numeric' }).format(
      date,
    );
  };
}
