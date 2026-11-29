import type { ReactNode } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useTeamWorkers } from '@/ipc/teamsQueries';
import type {
  PlaceTeamTask,
  Team,
  TeamJob,
  TeamJobState,
  TeamMember,
  TeamMemberName,
  TeamWorkerState,
} from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { PlainItem, PlainMenu, PlainSection } from '../lineup/PlainMenu';
import { jobWorkerKey, refOfKey, viewOf, workerKey } from '../model/workers';
import { MemberFace } from '../people/MemberFace';
import { LEAD_ROLE, roleName } from '../roles/roleName';
import { stateWord } from '../words';
import { usePlaceTask } from './useDispatchChanges';
import { roleWord } from './words';

/** The states a task may be moved in (`teams.placeTask`, as `team.reassign`). */
const MOVABLE: ReadonlySet<TeamJobState> = new Set([
  'queued',
  'changes_requested',
  'paused',
  'failed',
]);

/**
 * Whether the person may move or pin the task now: a team task that waits, paused or failed, of
 * a daemon that routes work (one older than dispatch says nothing of `dispatch`).
 */
export function isPlaceable(
  job: Pick<TeamJob, 'state' | 'place'>,
  team: Pick<Team, 'dispatch'>,
): boolean {
  return (
    team.dispatch !== undefined &&
    MOVABLE.has(job.state) &&
    Boolean(job.place?.team) &&
    job.place?.isLegacy !== true
  );
}

/** Members the daemon won't hand a task to now (`teams.placeTask` with a worker, not pinned). */
const UNABLE: ReadonlySet<TeamWorkerState> = new Set([
  'held',
  'signed_out',
  'five_hour_limit',
  'weekly_limit',
  'unavailable',
]);

/** Who a pin would hold the task to: the member it went to, else the one it is with. */
export function pinCandidate(job: TeamJob): TeamMemberName | null {
  const named = job.place?.placement?.worker;
  if (named) return named;
  const key = jobWorkerKey(job);
  return key && job.helperName ? { worker: refOfKey(key), name: job.helperName } : null;
}

/**
 * 改派 and 釘選 in one menu: give the task to a member of its role, move it to another role, hold
 * it to one member, or let dispatch place it again. Each goes through `teams.placeTask`; what
 * the person does here is theirs, and 監工 leaves it alone after.
 */
export function PlaceMenu({
  job,
  team,
  children,
  label,
}: {
  job: TeamJob;
  team: Team;
  /** The trigger: a react-aria button. */
  children: ReactNode;
  label?: string;
}) {
  const { t } = useTranslation();
  const place = usePlaceTask();
  const showError = useErrorToast();
  const placement = job.place?.placement;
  const current = team.roles.find((role) => role.id === job.place?.role);
  const holder = jobWorkerKey(job);
  const members = current?.members ?? [];
  const { data: workers } = useTeamWorkers();
  // Handing it over now needs room; pinning only says who, and waits for them.
  const whyNot = (member: TeamMember): string | null => {
    const view = viewOf(workers, workerKey(member.worker));
    if (view && UNABLE.has(view.state)) return stateWord(view.state, t);
    if (member.running >= member.concurrency) return t('teams.task.reassignFull');
    return null;
  };
  const others = team.roles.filter((role) => role.id !== LEAD_ROLE && role.id !== current?.id);
  const pin = pinCandidate(job);
  const canPin =
    pin !== null &&
    placement?.isPinned !== true &&
    members.some((member) => workerKey(member.worker) === workerKey(pin.worker));
  const isOwners = placement?.step === 'owner' || placement?.isPinned === true;
  const send = (params: Omit<PlaceTeamTask, 'job'>, done: string) =>
    place.mutate(
      { job: job.id, ...params },
      { onSuccess: () => announce(done), onError: (error) => showError(error) },
    );
  const disabled = [
    ...others.filter((role) => role.members.length === 0).map((role) => `move:${role.id}`),
    ...members
      .filter((member) => whyNot(member) !== null)
      .map((member) => `give:${workerKey(member.worker)}`),
  ];
  return (
    <MenuTrigger>
      {children}
      <PlainMenu
        aria-label={label ?? t('teamsDispatch.place.label', { title: job.title })}
        placement="bottom end"
        disabledKeys={disabled}
        onAction={(key) => {
          const [what, id = ''] = String(key).split(/:(.*)/s);
          if (what === 'give') {
            const member = current?.members.find((one) => workerKey(one.worker) === id);
            if (member) {
              send(
                { worker: member.worker, pin: false },
                t('teamsDispatch.place.given', { name: member.name }),
              );
            }
          } else if (what === 'move') {
            send(
              { role: id, pin: false },
              t('teamsDispatch.place.moved', { role: roleWord(team, id, t) }),
            );
          } else if (what === 'pin' && pin) {
            send(
              { worker: pin.worker, pin: true },
              t('teamsDispatch.place.pinned', { name: pin.name }),
            );
          } else if (what === 'auto') {
            send({ pin: false }, t('teamsDispatch.place.released'));
          }
        }}
      >
        {members.length > 0 && (
          <PlainSection title={t('teamsDispatch.place.give')}>
            {members.map((member) => {
              const key = workerKey(member.worker);
              return (
                <PlainItem
                  key={key}
                  id={`give:${key}`}
                  textValue={member.name}
                  icon={<MemberFace worker={member.worker} name={member.name} size="tiny" />}
                  detail={
                    key === holder
                      ? t('teamsDispatch.place.current')
                      : (whyNot(member) ?? undefined)
                  }
                >
                  {member.name}
                </PlainItem>
              );
            })}
          </PlainSection>
        )}
        {others.length > 0 && (
          <PlainSection title={t('teamsDispatch.place.move')}>
            {others.map((role) => (
              <PlainItem
                key={role.id}
                id={`move:${role.id}`}
                textValue={roleName(role, t)}
                detail={role.members.length === 0 ? t('teamsDispatch.place.noMembers') : undefined}
              >
                {roleName(role, t)}
              </PlainItem>
            ))}
          </PlainSection>
        )}
        {(canPin || isOwners) && (
          <PlainSection title={t('teamsDispatch.place.pinTitle')}>
            {canPin && pin && (
              <PlainItem id="pin">{t('teamsDispatch.place.pin', { name: pin.name })}</PlainItem>
            )}
            {isOwners && (
              <PlainItem id="auto">
                {placement?.isPinned
                  ? t('teamsDispatch.place.unpin')
                  : t('teamsDispatch.place.auto')}
              </PlainItem>
            )}
          </PlainSection>
        )}
      </PlainMenu>
    </MenuTrigger>
  );
}
