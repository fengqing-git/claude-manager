import { Check, ChevronDown, GitBranch } from 'lucide-react';
import { type CSSProperties, type ReactNode, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { TeamIntegration, TeamJob } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { IconButton } from '@/ui/IconButton';
import { folderName } from '../chat/goalWait';
import { useWhen } from '../words';
import { CheckResults } from './CheckResults';
import styles from './Integration.module.css';
import {
  canLand,
  integrationStatus,
  type LandRefusal,
  mergeProgress,
  statusTone,
} from './integrationModel';
import { problemWords, statusWords } from './integrationWords';
import { LandAction } from './LandAction';
import { LandRefusalNote } from './LandRefusalNote';
import { MergeQueue } from './MergeQueue';
import { ProblemNote } from './ProblemNote';

/**
 * One goal's integration branch in one repository, as one quiet line: the branch, 「已合 x／y」,
 * what it does now, and 「合併到 main」 when there is something to land. Its checks, what stops
 * it and its queue open below on request; a refused landing says why right under the line.
 */
export function IntegrationStrip({
  integration,
  jobs,
  checkName,
  showsFolder,
  hasFinalChecks = true,
  hidesFinalChecks = false,
  note,
}: {
  integration: TeamIntegration;
  jobs: readonly TeamJob[] | undefined;
  checkName: (id: string) => string;
  /** The goal has branches in more than one repository: each names its folder. */
  showsFolder: boolean;
  /** Its final acceptance runs a check (true while unknown). */
  hasFinalChecks?: boolean;
  /** The goal's acceptance matrix shows its final checks by platform, below. */
  hidesFinalChecks?: boolean;
  /** A line about the branch's final acceptance, first in its details. */
  note?: ReactNode;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const detailsId = useId();
  const [isOpen, setOpen] = useState(false);
  const [refusal, setRefusal] = useState<LandRefusal | 'unknown' | null>(null);
  const titleOf = (id: string) => jobs?.find((job) => job.id === id)?.title;
  const status = integrationStatus(integration, jobs);
  const progress = mergeProgress(integration, jobs);
  const problem = integration.problem ? problemWords(integration.problem, integration, t) : null;
  // A problem says more than an idle branch's own words; a busy or stopped one says what it does.
  const isQuiet = status.kind === 'empty' || status.kind === 'waiting' || status.kind === 'queued';
  const tone = problem && isQuiet ? 'warn' : statusTone(status);
  const sentence =
    problem && isQuiet ? problem.title : statusWords(status, integration, titleOf, checkName, t);
  const fill = progress.total > 0 ? progress.merged / progress.total : 0;
  const landedAt = status.kind === 'landed' ? when.clock(status.landing.at) : null;
  return (
    <section
      className={styles.integration}
      aria-label={t('teamsIntegration.panel.label', { branch: integration.branch })}
      data-state={integration.state}
    >
      <div className={styles.strip}>
        <span className={styles.branch} title={integration.branch}>
          <GitBranch aria-hidden="true" />
          <span className={styles.branchName}>{integration.branch}</span>
        </span>
        {showsFolder && (
          <span className={styles.folder} title={integration.repository}>
            {t('teamsIntegration.panel.folder', { name: folderName(integration.repository) })}
          </span>
        )}
        {progress.total > 0 && (
          <span className={styles.count}>
            <span className={styles.meter} aria-hidden="true">
              <i style={{ '--_fill': fill } as CSSProperties} />
            </span>
            <span aria-hidden="true">
              {t('teamsIntegration.panel.merged', {
                merged: progress.merged,
                total: progress.total,
              })}
            </span>
            <span className="visually-hidden">
              {t('teamsIntegration.panel.mergedLabel', {
                merged: progress.merged,
                total: progress.total,
              })}
            </span>
          </span>
        )}
        <span className={styles.status} data-tone={tone} role="status">
          {status.kind === 'landed' ? (
            <Check className={styles.statusIcon} aria-hidden="true" />
          ) : (
            <span className={styles.dot} data-tone={tone} aria-hidden="true" />
          )}
          <span className={styles.statusText} title={sentence}>
            {sentence}
          </span>
          {landedAt && <span className={styles.statusTime}>{landedAt}</span>}
        </span>
        <span className={styles.actions}>
          {canLand(integration) && (
            <LandAction
              integration={integration}
              merged={progress.merged}
              hasFinalChecks={hasFinalChecks}
              onRefused={setRefusal}
              onLanded={() => setRefusal(null)}
            />
          )}
          <IconButton
            label={
              isOpen ? t('teamsIntegration.panel.hideDetails') : t('teamsIntegration.panel.details')
            }
            icon={<ChevronDown className={styles.chevron} data-open={isOpen || undefined} />}
            size="small"
            aria-expanded={isOpen}
            aria-controls={detailsId}
            onPress={() => setOpen(!isOpen)}
          />
        </span>
      </div>
      <Collapse isOpen={refusal !== null}>
        {refusal !== null && (
          <LandRefusalNote
            refusal={refusal === 'unknown' ? null : refusal}
            integration={integration}
            onDismiss={() => setRefusal(null)}
          />
        )}
      </Collapse>
      <div id={detailsId}>
        <Collapse isOpen={isOpen}>
          <div className={styles.details}>
            {problem && integration.problem && (
              <ProblemNote problem={integration.problem} words={problem} note={integration.note} />
            )}
            {note}
            {!(hidesFinalChecks && integration.lastCheck?.when === 'final') && (
              <CheckResults check={integration.lastCheck} checkName={checkName} titleOf={titleOf} />
            )}
            <MergeQueue items={integration.items} titleOf={titleOf} />
            {integration.workBranch && (
              <p className={styles.hint}>
                {t('teamsIntegration.panel.pushNever', { branch: integration.workBranch })}
              </p>
            )}
          </div>
        </Collapse>
      </div>
    </section>
  );
}
