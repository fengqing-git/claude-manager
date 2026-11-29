import { ScanSearch } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { TeamReviewLink } from '@/ipc/types';
import { MemberFace } from '../people/MemberFace';
import { useTeamsNav } from '../useTeamsNav';
import styles from './FlowBlock.module.css';
import type { CrossReviewEntry } from './flowModel';
import marks from './Marks.module.css';
import { TaskLink } from './TaskLink';

/**
 * The task's cross review: who reviews it and in which round, the verdict, that it is the same
 * kind of AI when no other could, and the latest round's findings in the reviewer's words.
 */
export function ReviewSection({
  review,
  entry,
}: {
  review: TeamReviewLink | undefined;
  entry: CrossReviewEntry | undefined;
}) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  // The round still open, else the last that said something.
  const isOpen = review?.job !== undefined;
  const round = review?.round ?? entry?.round ?? 1;
  // A link without a verdict ended unsaid: its round's history entry says how, if it has one.
  const said = review && entry?.round !== review.round ? undefined : entry;
  const verdict = isOpen ? null : (review?.verdict ?? verdictOf(said));
  const reviewer = review?.reviewer;
  const reviewerName = reviewer?.name ?? entry?.reviewer?.name;
  const isSkipped =
    !isOpen && verdict === null && (said?.outcome === 'skipped' || said?.outcome === 'no_verdict');
  const tone = isOpen ? 'live' : verdict === 'pass' ? 'ok' : verdict ? 'warn' : undefined;
  const findings = entry?.findings ?? [];
  const isSameEngine = review?.sameEngine === true || entry?.sameEngine === true;
  return (
    <div className={styles.section}>
      <span className={styles.icon} data-tone={tone}>
        <ScanSearch aria-hidden="true" />
      </span>
      <div className={styles.body}>
        <p className={styles.reviewHead}>
          <span className={styles.reviewTitle}>{t('teamsIntegration.detail.review.title')}</span>
          {isSkipped && said && !review ? (
            <span className={styles.sub}>
              {t(`teamsIntegration.detail.review.${said.outcome as 'skipped' | 'no_verdict'}`)}
            </span>
          ) : (
            <>
              {reviewer && <MemberFace worker={reviewer.worker} name={reviewer.name} size="tiny" />}
              {reviewerName && (
                <span className={styles.reviewer}>
                  {t('teamsIntegration.detail.review.by', { name: reviewerName, round })}
                </span>
              )}
              {isSkipped && said && (
                <span className={styles.sub}>
                  {t(`teamsIntegration.detail.review.${said.outcome as 'skipped' | 'no_verdict'}`)}
                </span>
              )}
              {(isOpen || verdict !== null) && (
                <span className={marks.mark} data-tone={tone}>
                  {isOpen
                    ? t('teamsIntegration.detail.review.pending')
                    : verdict === 'pass'
                      ? t('teamsIntegration.detail.review.pass')
                      : t('teamsIntegration.detail.review.changes')}
                </span>
              )}
            </>
          )}
        </p>
        {isSameEngine && (
          <p className={styles.sub}>{t('teamsIntegration.detail.review.sameEngine')}</p>
        )}
        {entry && (entry.summary || findings.length > 0) && (
          <div className={styles.findings}>
            <p className={styles.findingsHead}>
              {t('teamsIntegration.detail.review.findings', { round: entry.round })}
            </p>
            {entry.summary && <p className={styles.quote}>{entry.summary}</p>}
            {findings.length > 0 && (
              <ul className={styles.findingList}>
                {findings.map((finding, index) => (
                  // biome-ignore lint/suspicious/noArrayIndexKey: findings are a fixed list in order.
                  <li key={index} className={styles.finding}>
                    <span className={styles.findingText}>{finding.text}</span>
                    {finding.file && (
                      <code className={styles.findingFile} title={finding.file}>
                        {finding.line ? `${finding.file}:${finding.line}` : finding.file}
                      </code>
                    )}
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
        {review?.job && (
          <TaskLink
            job={review.job}
            title={undefined}
            label={t('teamsIntegration.detail.review.openReview')}
            onOpen={() => review.job && go({ job: review.job }, { push: true })}
          />
        )}
      </div>
    </div>
  );
}

function verdictOf(entry: CrossReviewEntry | undefined): 'pass' | 'changes' | null {
  if (entry?.outcome === 'pass') return 'pass';
  if (entry?.outcome === 'changes') return 'changes';
  return null;
}
