import { ArrowLeftRight, MessageSquareText, Pin, PinOff } from 'lucide-react';
import { useId, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useTeamJobs } from '@/ipc/queries';
import { useTeamSuggestions } from '@/ipc/teamsQueries';
import type { Team, TeamJob } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Button } from '@/ui/Button';
import { announce } from '@/ui/LiveRegion';
import { isOnOpenCard } from '../dispatch/cards';
import { isPlaceable, PlaceMenu, pinCandidate } from '../dispatch/PlaceMenu';
import { PlacementBadges } from '../dispatch/PlacementBadges';
import { revealCard } from '../dispatch/revealCard';
import { SuggestionCard } from '../dispatch/SuggestionCard';
import { usePlaceTask } from '../dispatch/useDispatchChanges';
import {
  type AreaHolders,
  areaHolders,
  areaLockWords,
  dispatchWait,
  kindName,
  placementBadges,
  reasonSentence,
  roleWord,
  stepWord,
} from '../dispatch/words';
import { PlatformMark } from '../learning/PlatformMark';
import { jobsOfTeam } from '../model/teamJobs';
import { workerKey } from '../model/workers';
import { useTeamsNav } from '../useTeamsNav';
import { useWhen } from '../words';
import styles from './PlacementBlock.module.css';

/**
 * 安排: where dispatch put the task and why — the reason, which step of the fallback chain, what
 * the task says of its work, whether it is pinned — with 改派 and 釘選; a task waiting on the
 * person carries its suggestion card.
 */
export function PlacementBlock({ job, team }: { job: TeamJob; team: Team }) {
  const { t } = useTranslation();
  const when = useWhen();
  const go = useTeamsNav();
  const titleId = useId();
  const place = usePlaceTask();
  const showError = useErrorToast();
  const { data: cards } = useTeamSuggestions(team.id, team.dispatch !== undefined);
  const { data: jobs } = useTeamJobs();
  const titles = useMemo(
    () => new Map(jobsOfTeam(jobs, team.id).map((one) => [one.id, one.title])),
    [jobs, team.id],
  );
  const titleOf = (id: string) => titles.get(id);
  const placement = job.place?.placement;
  const work = job.place?.work;
  const card = placement?.suggestion
    ? cards?.find((one) => one.id === placement.suggestion)
    : undefined;
  const canPlace = isPlaceable(job, team);
  const reason = reasonSentence(placement, team, t);
  const open = cards
    ? new Set(cards.filter((one) => one.state === 'open').map((one) => one.id))
    : undefined;
  const wait = dispatchWait(job, t, when.clock, open, titleOf);
  // Held by tasks that change the same folders: the one it names opens from here.
  const lock =
    job.state === 'queued' && job.waiting?.reason === 'area_locked'
      ? areaHolders(job.waiting, titleOf)
      : null;
  // The team used today's hours: the words lead to the budget that holds it.
  const isBudget = job.state === 'queued' && job.waiting?.reason === 'budget_reached';
  const pin = pinCandidate(job);
  const role = team.roles.find((one) => one.id === job.place?.role);
  const canPin =
    canPlace &&
    pin !== null &&
    placement?.isPinned !== true &&
    (role?.members ?? []).some((member) => workerKey(member.worker) === workerKey(pin.worker));
  const badges = placementBadges(placement, team, t);
  // Where it was before, by how it left: named but empty, or emptied and routed away. What the
  // person placed says nothing of it.
  const fromRole =
    placement?.fromRole && placement.fromRole !== placement.role && placement.step !== 'owner'
      ? {
          role: placement.fromRole,
          wasNamed: placement.step === 'related_role' || placement.step === 'needs_owner',
        }
      : null;
  // A step a mark already names is not said twice.
  const isMarked = badges.some((badge) => badge.kind !== 'pinned');
  const facts = [
    placement && !isMarked ? stepWord(placement.step, placement, team, t) : null,
    work?.kind ? kindName(work.kind, t) : null,
    work?.size ? t(`teamsDispatch.size.${work.size}`) : null,
    work?.estimateMinutes
      ? t('teamsDispatch.detail.estimate', { count: work.estimateMinutes })
      : null,
    work?.engine
      ? t('teamsDispatch.detail.engine', { engine: t(`teamsDispatch.engine.${work.engine}`) })
      : null,
  ].filter((fact): fact is string => fact !== null);
  const unpin = () =>
    place.mutate(
      { job: job.id, pin: false },
      {
        onSuccess: () => announce(t('teamsDispatch.place.released')),
        onError: (error) => showError(error),
      },
    );
  const pinIt = () =>
    pin &&
    place.mutate(
      { job: job.id, worker: pin.worker, pin: true },
      {
        onSuccess: () => announce(t('teamsDispatch.place.pinned', { name: pin.name })),
        onError: (error) => showError(error),
      },
    );

  return (
    <section className={styles.block} aria-labelledby={titleId}>
      <div className={styles.head}>
        <h3 id={titleId} className={styles.title}>
          {t('teamsDispatch.detail.title')}
        </h3>
        {canPlace && (
          <div className={styles.actions}>
            {placement?.isPinned ? (
              <Button size="small" icon={<PinOff />} isPending={place.isPending} onPress={unpin}>
                {t('teamsDispatch.place.unpin')}
              </Button>
            ) : (
              canPin &&
              pin && (
                <Button size="small" icon={<Pin />} isPending={place.isPending} onPress={pinIt}>
                  {t('teamsDispatch.place.pin', { name: pin.name })}
                </Button>
              )
            )}
            <PlaceMenu job={job} team={team}>
              <Button size="small" icon={<ArrowLeftRight />}>
                {t('teamsDispatch.place.button')}
              </Button>
            </PlaceMenu>
          </div>
        )}
      </div>
      {placement ? (
        <>
          {placement.step === 'needs_owner' ? (
            // The card below says it; without one, an open card's mark, else what is left.
            !card &&
            (isOnOpenCard(job, open) ? (
              <p className={styles.reason}>
                <PlacementBadges badges={badges} />
              </p>
            ) : (
              <p className={styles.note}>{wait}</p>
            ))
          ) : (
            <p className={styles.reason}>
              <PlacementBadges badges={badges} />
              {reason}
            </p>
          )}
          {(facts.length > 0 || hasPlatform(work?.platform)) && (
            <p className={styles.facts}>
              <PlatformMark platform={work?.platform} className={styles.platform} />
              {facts.join(' · ')}
            </p>
          )}
          {fromRole && (
            <p className={styles.note}>
              {t(
                fromRole.wasNamed ? 'teamsDispatch.detail.fromRole' : 'teamsDispatch.detail.wasIn',
                {
                  role: roleWord(team, fromRole.role, t),
                },
              )}
            </p>
          )}
          {placement.step !== 'needs_owner' && (
            <p className={styles.note}>
              {placement.isPinned && placement.worker
                ? t('teamsDispatch.detail.pinned', { name: placement.worker.name })
                : t('teamsDispatch.detail.unpinned')}
            </p>
          )}
        </>
      ) : (
        <p className={styles.note}>{t('teamsDispatch.detail.legacy')}</p>
      )}
      <Collapse isOpen={wait !== null && placement?.step !== 'needs_owner'} gap="6px">
        <p className={styles.wait} role="status">
          {lock?.named ? (
            <AreaLockWait holders={lock} onOpen={(id) => go({ job: id }, { push: true })} />
          ) : (
            wait
          )}
          {isBudget && (
            <>
              <span aria-hidden="true"> · </span>
              <button
                type="button"
                className={styles.holder}
                onClick={() => go({ file: 'dispatch' }, { push: true })}
              >
                {t('teamsDispatch.wait.raiseBudget')}
              </button>
            </>
          )}
        </p>
      </Collapse>
      {/* The card while the task waits on it; applied, it folds away with the wait. */}
      <Collapse isOpen={card !== undefined} gap="6px">
        {card && (
          <div className={styles.card}>
            <SuggestionCard card={card} team={team} isCompact />
            {card.goal && card.state === 'open' && (
              <Button
                size="small"
                variant="plain"
                icon={<MessageSquareText />}
                className={styles.seeInChat}
                onPress={() => {
                  go({ tab: 'chat', goal: card.goal, job: undefined });
                  revealCard(card.id);
                }}
              >
                {t('teamsDispatch.card.seeInChat')}
              </Button>
            )}
          </div>
        )}
      </Collapse>
    </section>
  );
}

/** A task that must work somewhere in particular. */
const hasPlatform = (platform: string | undefined) => platform !== undefined && platform !== 'any';

/** Where the holder's title goes in the sentence, so the words stay one translation. */
const SLOT = '\uE000';

/** 「等「X」合併：改到同樣的資料夾」 with X a link that opens that task. */
function AreaLockWait({
  holders,
  onOpen,
}: {
  holders: AreaHolders;
  onOpen: (job: string) => void;
}) {
  const { t } = useTranslation();
  const { named } = holders;
  if (!named) return <>{areaLockWords(holders, t)}</>;
  const [before = '', after = ''] = areaLockWords(holders, t, SLOT).split(SLOT);
  return (
    <>
      {before}
      <button
        type="button"
        className={styles.holder}
        aria-label={t('teamsDispatch.wait.openHolder', { title: named.title })}
        onClick={() => onOpen(named.job)}
      >
        {named.title}
      </button>
      {after}
    </>
  );
}
