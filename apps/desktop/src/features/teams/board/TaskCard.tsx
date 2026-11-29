import { ArrowRight } from 'lucide-react';
import { type CSSProperties, memo, useId, useRef } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { Team, TeamActivity, TeamJob, TeamMemberName } from '@/ipc/types';
import { PlacementBadges } from '../dispatch/PlacementBadges';
import { useOpenCards } from '../dispatch/useOpenCards';
import { placementBadges } from '../dispatch/words';
import { FlowMarks } from '../integration/FlowMarks';
import { flowMarks } from '../integration/flowModel';
import { PlatformMark } from '../learning/PlatformMark';
import { cardStanding, standingTone } from '../model/standing';
import { isEnded, isRunning } from '../model/teamJobs';
import { MemberFace } from '../people/MemberFace';
import { roleInks } from '../roles/roleName';
import { useWhen } from '../words';
import { CutTip, isCut } from './CutTip';
import { JobStateChip, useStandingWord } from './JobStateChip';
import styles from './TaskCard.module.css';
import { useWhoLine } from './useWhoLine';

const MAX_SEGMENTS = 10;

/** Who had each task before it changed hands last, as the feed says, by task. */
export function previousWorkers(
  activity: readonly TeamActivity[] | undefined,
): ReadonlyMap<string, TeamMemberName> {
  const found = new Map<string, TeamMemberName>();
  for (const entry of activity ?? []) {
    if (entry.job && entry.what.kind === 'handedOver') found.set(entry.job, entry.what.from);
  }
  return found;
}

/**
 * One task on the board: where it stands, its steps, what it does this moment, who does it and
 * who had it before. The whole card opens the task.
 */
export const TaskCard = memo(function TaskCard({
  job,
  team,
  previous,
  waitsFor,
  onOpen,
}: {
  job: TeamJob;
  team: Team;
  /** Who had it before it changed hands last. */
  previous: TeamMemberName | undefined;
  /** The title of the first task it waits for. */
  waitsFor: string | undefined;
  onOpen: (job: string) => void;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const titleRef = useRef<HTMLButtonElement>(null);
  const tickRef = useRef<HTMLParagraphElement>(null);
  const whoRef = useRef<HTMLSpanElement>(null);
  const marksId = useId();
  const platformId = useId();
  const hasMarks = flowMarks(job).length > 0;
  const platform = job.place?.work?.platform;
  const hasPlatform = platform !== undefined && platform !== 'any';
  const describedBy = [hasPlatform ? platformId : null, hasMarks ? marksId : null]
    .filter(Boolean)
    .join(' ');
  const who = useWhoLine(team)(job, waitsFor);
  const open = useOpenCards(team.id);
  const standingWord = useStandingWord(open)(job);
  const standing = cardStanding(job, open);
  const role = team.roles.find((one) => one.id === job.place?.role);
  // Who-lines say what waits on the person; the marks say what is out of the ordinary.
  const badges = placementBadges(job.place?.placement, team, t).filter(
    (badge) => badge.kind !== 'needsOwner' && badge.kind !== 'related',
  );
  const progress = job.place?.progress;
  const before = (job.place?.handovers ?? 0) > 0 ? previous : undefined;
  const isWaiting = standing === 'queued' || standing === 'decide';
  const hasWorker = Boolean(job.helper || job.agent) && !isWaiting;
  const isLive = isRunning(job.state);
  const time = isWaiting
    ? null
    : isEnded(job.state)
      ? when.clock(job.updatedAt)
      : when.relative(job.updatedAt);
  return (
    <article
      className={styles.card}
      data-tone={standingTone(standing)}
      data-standing={standing}
      style={roleInks(role) as CSSProperties}
    >
      <div className={styles.head}>
        <JobStateChip job={job} />
        <PlacementBadges badges={badges} className={styles.badges} />
        <PlatformMark platform={platform} id={platformId} />
        {time && <span className={styles.time}>{time}</span>}
      </div>
      <h4 className={styles.title}>
        <CutTip
          isShort={() => isCut(titleRef.current) || isCut(tickRef.current) || isCut(whoRef.current)}
          content={
            <span className={styles.tip}>
              <span className={styles.tipTitle}>{job.title}</span>
              {isLive && job.step && <span className={styles.tipLine}>▸ {job.step}</span>}
              {who && <span className={styles.tipLine}>{who}</span>}
            </span>
          }
        >
          <Button
            ref={titleRef}
            className={styles.open}
            data-card-open=""
            aria-describedby={describedBy || undefined}
            aria-label={t('teams.board.cardLabel', {
              title: job.title,
              standing: standingWord,
              who,
            })}
            onPress={() => onOpen(job.id)}
          >
            {job.title}
          </Button>
        </CutTip>
      </h4>
      {hasMarks && <FlowMarks job={job} id={marksId} className={styles.flow} />}
      {progress && progress.total > 0 && (
        <span className={styles.segments} aria-hidden="true">
          {Array.from({ length: Math.min(progress.total, MAX_SEGMENTS) }, (_, index) => (
            <i
              // biome-ignore lint/suspicious/noArrayIndexKey: a segment is its step.
              key={index}
              data-tone={
                index < progress.done
                  ? 'done'
                  : index === progress.done && isLive
                    ? 'active'
                    : 'todo'
              }
            >
              <b />
            </i>
          ))}
        </span>
      )}
      {standing === 'needsYou' && job.question && (
        <blockquote className={styles.question}>
          {t('teams.board.quote', { text: job.question.question })}
        </blockquote>
      )}
      {isLive && job.step && (
        <p ref={tickRef} className={styles.tick}>
          <span className={styles.tickMark} aria-hidden="true">
            ▸
          </span>
          {job.step}
        </p>
      )}
      <div className={styles.foot}>
        <span className={styles.who} data-quiet={!hasWorker || undefined}>
          {hasWorker && before && (
            <>
              <MemberFace worker={before.worker} name={before.name} size="small" isFaint />
              <ArrowRight className={styles.handover} size={11} aria-hidden="true" />
            </>
          )}
          {hasWorker && (
            <MemberFace
              worker={job.helper ? { account: job.helper } : { agent: job.agent ?? '' }}
              name={job.helperName}
              size="small"
            />
          )}
          <span ref={whoRef} className={styles.whoText}>
            {who}
          </span>
        </span>
        {standing === 'needsYou' && (
          <span className={styles.replyHint} aria-hidden="true">
            {t('teams.board.reply')}
          </span>
        )}
      </div>
    </article>
  );
});
