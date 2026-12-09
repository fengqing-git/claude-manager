import { Unplug } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import type { CrewJob } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { useFormat } from '@/lib/useFormat';
import { Button as ActionButton } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { Disclosure } from '@/ui/Disclosure';
import { useWhen } from '../useWhen';
import styles from './Jobs.module.css';
import { jobLength, jobOutcome, jobProcess } from './jobModel';

/**
 * One background job: how it stands, whose it is, its command and process, its last words and
 * the file they go to.
 */
export function JobRow({
  job,
  owner,
  onOpenOwner,
  onStop,
  now,
}: {
  job: CrewJob;
  /** The task's or goal's title; absent while unknown. */
  owner: string | undefined;
  /** Opens the task or goal it runs for. */
  onOpenOwner: (() => void) | undefined;
  onStop: () => void;
  now: number;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const when = useWhen();
  const host = useHost();
  const outcome = jobOutcome(job);
  const length = jobLength(job, now);
  const pid = jobProcess(job);
  const log = job.log;
  const state =
    outcome === 'failed'
      ? t('crewPanels.jobs.failed', { code: job.exitCode ?? 0 })
      : t(`crewPanels.jobs.state.${outcome}`);
  const facts = [
    ...(length === null ? [] : [format.duration(length)]),
    ...(job.endedAt ? [when.ago(job.endedAt, now)] : []),
  ];
  const whose = job.task
    ? (owner ?? t('crewPanels.jobs.aTask'))
    : owner
      ? t('crewPanels.jobs.leadOf', { goal: owner })
      : t('crewPanels.jobs.lead');
  return (
    <div className={styles.job} data-outcome={outcome}>
      <div className={styles.top}>
        <span className={styles.dot} aria-hidden="true" />
        <span className={styles.state}>{state}</span>
        {facts.length > 0 && <span className={styles.facts}>{facts.join(' · ')}</span>}
        <span className={styles.spacer} />
        {job.state === 'running' && (
          <ActionButton
            size="small"
            tone="danger"
            aria-label={t('crewPanels.jobs.stopOf', { command: job.command })}
            onPress={onStop}
          >
            {t('crewPanels.jobs.stop')}
          </ActionButton>
        )}
      </div>
      <code className={styles.command}>{job.command}</code>
      <div className={styles.meta}>
        {onOpenOwner ? (
          <Button className={styles.owner} onPress={onOpenOwner}>
            {whose}
          </Button>
        ) : (
          <span className={styles.ownerText}>{whose}</span>
        )}
        {job.isDetached && (
          <span className={styles.detached}>
            <Unplug aria-hidden="true" />
            {t('crewPanels.jobs.detached')}
          </span>
        )}
        {pid !== null && <span className={styles.pid}>{t('crewPanels.jobs.pid', { pid })}</span>}
      </div>
      <Disclosure title={t('crewPanels.jobs.output')} level={4} className={styles.more}>
        <div className={styles.block}>
          <div className={styles.blockHead}>
            <span>{t('crewPanels.jobs.command')}</span>
            <CopyButton
              size="small"
              label={t('crewPanels.jobs.copy')}
              onCopy={() => host.copyText(job.command)}
            />
          </div>
          <pre className={styles.pre}>{job.command}</pre>
        </div>
        <div className={styles.block}>
          <div className={styles.blockHead}>
            <span>{t('crewPanels.jobs.tail')}</span>
          </div>
          {job.tail?.trim() ? (
            // biome-ignore lint/a11y/noNoninteractiveTabindex: a scrolling box the keys can reach.
            <pre className={styles.pre} data-tail tabIndex={0}>
              {job.tail.trimEnd()}
            </pre>
          ) : (
            <p className={styles.noOutput}>{t('crewPanels.jobs.noOutput')}</p>
          )}
        </div>
        {log && (
          <div className={styles.block}>
            <div className={styles.blockHead}>
              <span>{t('crewPanels.jobs.log')}</span>
              <CopyButton
                size="small"
                label={t('crewPanels.jobs.copyLog')}
                onCopy={() => host.copyText(log)}
              />
            </div>
            <p className={styles.path}>{tildePath(log)}</p>
          </div>
        )}
      </Disclosure>
    </div>
  );
}
