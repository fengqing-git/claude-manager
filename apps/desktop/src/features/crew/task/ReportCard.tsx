import {
  Check,
  ChevronRight,
  CircleDashed,
  CircleHelp,
  FileDiff,
  Hourglass,
  X,
} from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewTask } from '@/ipc/crewQueries';
import type { CrewProject, CrewStanding, CrewTask } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import { oneLine } from '../model/taskWords';
import styles from './ReportCard.module.css';
import { ReportDetails } from './ReportDetails';
import { ReviewFindings } from './ReviewFindings';

const MARKS: Readonly<Record<CrewStanding, typeof Check>> = {
  done: Check,
  failed: X,
  unverified: CircleDashed,
  waiting_external: Hourglass,
  needs_decision: CircleHelp,
};

/**
 * What a task reported, over its box: how it stands in plain words and its conclusion first,
 * what it asks the person to decide, a review's comments, and the rest when opened.
 */
export function ReportCard({
  project,
  folder,
  task,
  onShowChanges,
}: {
  project: CrewProject;
  /** The folder its goal works in. */
  folder: string | undefined;
  task: CrewTask;
  /** Opens what it changed, at a file and line. */
  onShowChanges: (path: string, line?: number) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const titleId = useId();
  const panelId = useId();
  // Over for good, the report is what there is to read.
  const [isOpen, setIsOpen] = useState(task.state === 'closed');
  const { data: detail } = useCrewTask(task.id);
  const card = detail?.reportCard;
  const standing =
    card?.standing ?? task.standing ?? (task.outcome === 'failed' ? 'failed' : 'done');
  const conclusion = card?.conclusion ?? oneLine(task.summary);
  const report = detail?.report ?? task.summary;
  const full = report && oneLine(report) !== oneLine(conclusion) ? report : undefined;
  const files = detail?.files ?? [];
  const hasDetails = Boolean(
    full ||
      files.length > 0 ||
      card?.nextStep ||
      card?.forLead ||
      card?.evidence?.length ||
      card?.files?.length,
  );
  const { changes } = task;
  const Mark = MARKS[standing];
  const title =
    standing === 'done' || standing === 'failed'
      ? t(`crew.report.${standing}`)
      : t(`crewTask.standing.${standing}`);

  const head = (
    <>
      <span className={styles.mark} aria-hidden="true">
        <Mark />
      </span>
      <span id={titleId} className={styles.title}>
        {title}
      </span>
      {changes && (
        <span className={styles.changes}>
          <FileDiff aria-hidden="true" />
          <span aria-hidden="true">{format.number(changes.files)}</span>
          <span className={styles.plus} aria-hidden="true">
            +{format.number(changes.insertions)}
          </span>
          <span className={styles.minus} aria-hidden="true">
            −{format.number(changes.deletions)}
          </span>
          <span className="visually-hidden">
            {t('crew.report.changes', {
              files: changes.files,
              added: changes.insertions,
              removed: changes.deletions,
            })}
          </span>
        </span>
      )}
    </>
  );

  return (
    <section className={styles.card} data-standing={standing} aria-labelledby={titleId}>
      <h3 className={styles.headLine}>
        {hasDetails ? (
          <button
            type="button"
            className={styles.head}
            aria-expanded={isOpen}
            aria-controls={panelId}
            onClick={() => setIsOpen(!isOpen)}
          >
            {head}
            <ChevronRight
              className={styles.chevron}
              data-open={isOpen || undefined}
              aria-hidden="true"
            />
          </button>
        ) : (
          <span className={classNames(styles.head, styles.still)}>{head}</span>
        )}
      </h3>
      {(conclusion || card?.forBoss) && (
        <div className={styles.lead}>
          {conclusion && <p className={styles.conclusion}>{conclusion}</p>}
          {card?.forBoss && (
            <div className={styles.boss}>
              <p className={styles.bossLabel}>{t('crewTask.report.forBoss')}</p>
              <p className={styles.bossText}>{card.forBoss}</p>
            </div>
          )}
        </div>
      )}
      {task.review && <ReviewFindings task={task} review={task.review} card={card} />}
      {hasDetails && (
        <div id={panelId}>
          <Collapse isOpen={isOpen}>
            <ReportDetails
              project={project}
              repository={folder ?? project.folders[0]}
              task={task}
              card={card}
              full={full}
              files={files}
              onShowChanges={onShowChanges}
            />
          </Collapse>
        </div>
      )}
    </section>
  );
}
