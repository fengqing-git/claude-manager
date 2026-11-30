import { X } from 'lucide-react';
import { type RefObject, useRef } from 'react';
import { Button, Dialog, Heading, OverlayArrow, Popover } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { effortLabel } from '@/features/team/effortLabel';
import { useAgentOptions } from '@/ipc/queries';
import { useTeams } from '@/ipc/teamsQueries';
import type {
  HostAgent,
  InstanceView,
  Team,
  TeamMember,
  TeamRole,
  TeamWorkerProfile,
  TeamWorkerRest,
  TeamWorkerView,
} from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Switch } from '@/ui/Switch';
import type { SeatProfile } from '../dispatch/defaults';
import { quotaWords } from '../dispatch/words';
import { OutcomesField } from '../learning/OutcomesField';
import { workerKey } from '../model/workers';
import { LEAD_ROLE, roleName } from '../roles/roleName';
import { MAX_CONCURRENCY, MIN_CONCURRENCY, quotaOf } from '../settings/members/memberModel';
import { teamName } from '../settings/projects/teamName';
import { useHoldWorker } from '../useTeamsMutations';
import { useTeamsNav } from '../useTeamsNav';
import { EffortPicker, ModelPicker, Stepper } from './ChoicePickers';
import {
  choiceLabel,
  choiceSet,
  effortsFor,
  otherShares,
  type SeatState,
  takesRoleChoices,
} from './lineupModel';
import styles from './MemberPopover.module.css';
import { ProfileFields } from './ProfileFields';
import { RestNote } from './RestNote';
import { SeatFace } from './SeatFace';

export type MemberPatch = Partial<Pick<TeamMember, 'model' | 'effort' | 'concurrency'>>;

/**
 * One member's settings in one role, beside its card: its model and reasoning effort (its own,
 * or the role's), how many tasks it runs at once here, its place in the order, pausing it, its
 * live view, and taking it out of the role. Changes apply from its next task.
 */
export function MemberPopover({
  team,
  role,
  member,
  rest,
  position,
  total,
  view,
  agent,
  state,
  profile,
  storedProfile,
  instances,
  agents,
  triggerRef,
  isOpen,
  onOpenChange,
  onPatch,
  onMove,
  onRemove,
}: {
  team: Team;
  role: TeamRole;
  member: TeamMember;
  /** Why the scheduler gives it nothing new now, if it rests. */
  rest?: TeamWorkerRest;
  position: number;
  total: number;
  view: TeamWorkerView | undefined;
  agent: HostAgent | undefined;
  state: SeatState;
  /** What it is scored by in this role. */
  profile: SeatProfile;
  /** Its profile as `teams.profiles` lists it; none from an older daemon. */
  storedProfile: TeamWorkerProfile | undefined;
  instances: readonly InstanceView[] | undefined;
  agents: readonly HostAgent[] | undefined;
  triggerRef: RefObject<HTMLElement | null>;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  /** `isStep`: one of quick steps, kept together a moment later. */
  onPatch: (patch: MemberPatch, isStep?: boolean) => void;
  onMove: (offset: -1 | 1) => void;
  onRemove: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const go = useTeamsNav();
  const hold = useHoldWorker();
  const showError = useErrorToast();
  const { data: teams } = useTeams();
  const isAgent = 'agent' in member.worker;
  const options = useAgentOptions(
    agent?.kind ?? 'custom',
    agent?.program ?? '',
    isOpen && isAgent && agent !== undefined,
  );
  const set = choiceSet(member.worker, agent, options, agents !== undefined);
  const takesRole = takesRoleChoices(member.worker, agent);
  const name = roleName(role, t);
  const roleModel = role.model ? choiceLabel(role.model, options.data) : null;
  const followedModel = takesRole ? (role.model ?? null) : (agent?.model ?? null);
  const followedEffort = takesRole ? (role.effort ?? null) : (agent?.effort ?? null);
  const modelInUse = member.model ?? followedModel;
  const efforts = effortsFor(set, modelInUse);
  const isPaused = view?.state === 'held';
  const earlier = useRef<HTMLButtonElement>(null);
  const later = useRef<HTMLButtonElement>(null);
  const usage = (() => {
    if (isAgent) return quotaWords(view?.quota, true, t);
    if (view?.kind !== 'account') return null;
    const fiveHour = quotaOf(view, 'five_hour', Date.now()).percent;
    const weekly = quotaOf(view, 'weekly', Date.now()).percent;
    if (fiveHour === null && weekly === null) return null;
    return t('teamsSettings.popover.usage', {
      fiveHour: fiveHour === null ? '—' : `${fiveHour}%`,
      weekly: weekly === null ? '—' : `${weekly}%`,
    });
  })();

  const follow = takesRole
    ? {
        label: t('teamsSettings.popover.followRole'),
        detail: roleModel ?? t('teamsSettings.seat.accountDefault'),
      }
    : {
        label: t('teamsSettings.popover.followAgent'),
        detail: agent?.model ? choiceLabel(agent.model, options.data) : null,
      };

  const pickModel = (model: string | null) => {
    const nextModel = model ?? followedModel;
    const allowed = effortsFor(set, nextModel);
    // An effort the new model does not take goes with the old model.
    const keepsEffort = member.effort === undefined || allowed.includes(member.effort);
    onPatch({ model: model ?? undefined, ...(keepsEffort ? {} : { effort: undefined }) });
  };

  const shares = otherShares(view, team.id, role.id);
  const shareWords = [
    t('teamsSettings.popover.here', { count: member.concurrency }),
    ...shares.map((share) => {
      if (share.team === team.id) {
        const other = team.roles.find((one) => one.id === share.role);
        return t('teamsSettings.popover.shareRole', {
          role: other ? roleName(other, t) : share.role,
          count: share.concurrency,
        });
      }
      const other = teams?.find((one) => one.id === share.team);
      return t('teamsSettings.popover.shareTeam', {
        team: other ? teamName(other, instances, t) : share.team,
        count: share.concurrency,
      });
    }),
  ];
  const sharesLine =
    shares.length === 0 && view?.limit === undefined
      ? t('teamsSettings.popover.onlyHere')
      : view?.limit !== undefined
        ? t('teamsSettings.popover.shares', {
            name: member.name,
            limit: view.limit,
            list: format.list(shareWords),
          })
        : t('teamsSettings.popover.sharesNoLimit', {
            name: member.name,
            list: format.list(shareWords),
          });

  const resetWord = followedEffort
    ? t(
        takesRole ? 'teamsSettings.popover.resetEffort' : 'teamsSettings.popover.resetEffortAgent',
        { effort: effortLabel(followedEffort, t) },
      )
    : t(
        takesRole
          ? 'teamsSettings.popover.resetEffortNone'
          : 'teamsSettings.popover.resetEffortAgentNone',
      );
  const followWord = followedEffort
    ? t(
        takesRole
          ? 'teamsSettings.popover.followsEffort'
          : 'teamsSettings.popover.followsAgentEffort',
        {
          effort: effortLabel(followedEffort, t),
        },
      )
    : null;

  return (
    <Popover
      triggerRef={triggerRef}
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      placement="end top"
      offset={14}
      crossOffset={-18}
      containerPadding={12}
      className={styles.popover}
    >
      <OverlayArrow className={styles.arrow}>
        <svg width={16} height={16} viewBox="0 0 16 16" aria-hidden="true">
          <path d="M0 0 L8 8 L16 0" />
        </svg>
      </OverlayArrow>
      <Dialog
        className={styles.dialog}
        aria-label={t('teamsSettings.popover.label', { name: member.name, role: name })}
      >
        {() => (
          <>
            <div className={styles.head}>
              <SeatFace
                worker={member.worker}
                name={member.name}
                instances={instances}
                agents={agents}
                state={state}
                size="medium"
                className={styles.face}
              />
              <div className={styles.titles}>
                <Heading slot="title" className={styles.name}>
                  {member.name}
                </Heading>
                <span className={styles.where}>
                  {t('teamsSettings.popover.where', { role: name, position })}
                </span>
                {usage && <span className={styles.usage}>{usage}</span>}
              </div>
              <Button
                className={styles.close}
                aria-label={t('teamsSettings.popover.close')}
                onPress={() => onOpenChange(false)}
              >
                <X aria-hidden="true" />
              </Button>
            </div>

            {rest && (
              <RestNote rest={rest} worker={member.worker} name={member.name} now={Date.now()} />
            )}

            <section className={styles.field}>
              <div className={styles.fieldHead}>
                <span className={styles.fieldLabel}>{t('teamsSettings.popover.model')}</span>
                {takesRole && (
                  <span className={styles.aside}>
                    {roleModel
                      ? t('teamsSettings.popover.roleDefault', { model: roleModel })
                      : t('teamsSettings.popover.noRoleDefault')}
                  </span>
                )}
              </div>
              {set.kind === 'none' ? (
                <p
                  className={styles.note}
                  role={set.reason === 'unreadable' ? 'status' : undefined}
                >
                  {t(`teamsSettings.popover.${set.reason}`, { problem: set.problem ?? '' })}
                  {set.reason === 'unreadable' && (
                    <Button
                      className={styles.link}
                      isPending={options.isRefreshing}
                      onPress={() => {
                        options.refresh().catch((error: unknown) => showError(error));
                      }}
                    >
                      {t('teamsSettings.popover.retry')}
                    </Button>
                  )}
                  {/* Choices that cannot be read can still be let go of. */}
                  {(member.model || member.effort) && (
                    <Button
                      className={styles.link}
                      onPress={() => onPatch({ model: undefined, effort: undefined })}
                    >
                      {t(
                        takesRole
                          ? 'teamsSettings.popover.resetAllRole'
                          : 'teamsSettings.popover.resetAll',
                      )}
                    </Button>
                  )}
                </p>
              ) : (
                <ModelPicker
                  label={t('teamsSettings.popover.modelOf', { name: member.name })}
                  follow={follow}
                  main={set.kind === 'claude' ? set.main : set.models}
                  more={set.kind === 'claude' ? set.more : []}
                  value={member.model ?? null}
                  onChange={pickModel}
                />
              )}
            </section>

            {set.kind !== 'none' && (
              <section className={styles.field}>
                <div className={styles.fieldHead}>
                  <span className={styles.fieldLabel}>{t('teamsSettings.popover.effort')}</span>
                  {member.effort ? (
                    <Button className={styles.link} onPress={() => onPatch({ effort: undefined })}>
                      {resetWord}
                    </Button>
                  ) : (
                    followWord && <span className={styles.aside}>{followWord}</span>
                  )}
                </div>
                {efforts.length > 0 ? (
                  <EffortPicker
                    label={t('teamsSettings.popover.effortOf', { name: member.name })}
                    efforts={efforts}
                    value={member.effort ?? null}
                    followed={followedEffort}
                    onChange={(effort) => onPatch({ effort })}
                  />
                ) : (
                  <p className={styles.note}>{t('teamsSettings.popover.noEffort')}</p>
                )}
              </section>
            )}

            {role.id !== LEAD_ROLE && (
              <ProfileFields member={member} stored={storedProfile} seat={profile} />
            )}

            {role.id !== LEAD_ROLE && (
              <OutcomesField
                team={team.id}
                worker={member.worker}
                name={member.name}
                isOpen={isOpen}
              />
            )}

            <div className={styles.line}>
              <div className={styles.lineText}>
                <span className={styles.lineTitle}>
                  {t(
                    role.id === LEAD_ROLE
                      ? 'teamsSettings.popover.leadConcurrency'
                      : 'teamsSettings.popover.concurrency',
                  )}
                </span>
                <span className={styles.lineHint}>{sharesLine}</span>
              </div>
              <Stepper
                label={t('teamsSettings.popover.concurrencyOf', { name: member.name })}
                decreaseLabel={t('teamsSettings.popover.decrease')}
                increaseLabel={t('teamsSettings.popover.increase')}
                value={member.concurrency}
                minValue={MIN_CONCURRENCY}
                maxValue={MAX_CONCURRENCY}
                onChange={(concurrency) => onPatch({ concurrency }, true)}
              />
            </div>

            <div className={styles.line}>
              <div className={styles.lineText}>
                <span className={styles.lineTitle}>{t('teamsSettings.popover.order')}</span>
                <span className={styles.lineHint}>{t('teamsSettings.popover.orderHint')}</span>
              </div>
              <div className={styles.pair}>
                <Button
                  ref={earlier}
                  className={styles.small}
                  isDisabled={position <= 1}
                  onPress={() => {
                    onMove(-1);
                    // At the front this button turns off: the focus stays in the popover.
                    if (position - 1 <= 1) window.setTimeout(() => later.current?.focus(), 0);
                  }}
                >
                  {t('teamsSettings.popover.earlier')}
                </Button>
                <Button
                  ref={later}
                  className={styles.small}
                  isDisabled={position >= total}
                  onPress={() => {
                    onMove(1);
                    if (position + 1 >= total) window.setTimeout(() => earlier.current?.focus(), 0);
                  }}
                >
                  {t('teamsSettings.popover.later')}
                </Button>
              </div>
            </div>

            <div className={styles.line}>
              <div className={styles.lineText}>
                <span className={styles.lineTitle}>{t('teamsSettings.popover.pause')}</span>
                <span className={styles.lineHint}>{t('teamsSettings.popover.pauseHint')}</span>
              </div>
              <Switch
                aria-label={t('teamsSettings.popover.pauseLabel', { name: member.name })}
                isSelected={isPaused}
                isDisabled={hold.isPending}
                onChange={(isHeld) =>
                  hold.mutate(
                    { worker: member.worker, isHeld },
                    { onError: (error) => showError(error) },
                  )
                }
              />
            </div>

            <div className={styles.rule} />

            <div className={styles.foot}>
              <Button className={styles.danger} onPress={onRemove}>
                {t('teamsSettings.popover.remove', { role: name })}
              </Button>
              <Button
                className={styles.link}
                onPress={() => {
                  onOpenChange(false);
                  go({ who: workerKey(member.worker) }, { push: true });
                }}
              >
                {t('teamsSettings.popover.live')}
              </Button>
              <span className={styles.spacer} />
              <span className={styles.effect}>{t('teamsSettings.popover.nextTask')}</span>
            </div>
          </>
        )}
      </Dialog>
    </Popover>
  );
}
