import { CircleAlert, RotateCw, TriangleAlert, X } from 'lucide-react';
import { Fragment, useEffect, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import type { DevBuild } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { Disclosure } from '@/ui/Disclosure';
import { IconButton } from '@/ui/IconButton';
import { announce } from '@/ui/LiveRegion';
import styles from './BuildFailure.module.css';
import { buildHeadline, failureLog, otherProblems } from './buildText';
import { ProblemList } from './ProblemList';

export interface BuildFailureProps {
  build: DevBuild;
  /**
   * Said first, for a plugin that goes on running: 「編不過，仍在執行上一版」. It also makes the
   * failure a warning rather than an error.
   */
  lead?: string;
  onRetry?: () => void;
  isRetrying?: boolean;
  /** Puts the failure away until another build fails. */
  onDismiss?: () => void;
}

/**
 * Why a build stopped: the app's own words for the failure and how to fix it, with the command
 * that does when there is one; then what the compiler found and the log, which holds the tools'
 * own message unless the app has no words of its own for the failure.
 * Everything from the tools stays plain text.
 */
export function BuildFailure({ build, lead, onRetry, isRetrying, onDismiss }: BuildFailureProps) {
  const { t } = useTranslation();
  const host = useHost();
  const titleId = useId();
  const headline = buildHeadline(build.error, t);
  const problems = otherProblems(build);
  const message = headline.isKnown ? null : build.error?.message;
  const log = failureLog(build, headline.isKnown);
  const tone = lead ? 'warn' : 'danger';

  useEffect(() => {
    announce(`${lead ?? t('developer.build.failed')} ${headline.title}`);
  }, [lead, headline.title, t]);

  return (
    <section className={styles.failure} data-tone={tone} aria-labelledby={titleId}>
      <span className={styles.icon} aria-hidden="true">
        {tone === 'warn' ? <TriangleAlert /> : <CircleAlert />}
      </span>
      <div className={styles.body}>
        <div className={styles.head}>
          <h3 id={titleId} className={styles.title}>
            {lead ?? headline.title}
          </h3>
          {onDismiss && (
            <IconButton
              size="small"
              className={styles.dismiss}
              label={t('common.dismiss')}
              icon={<X />}
              onPress={onDismiss}
            />
          )}
        </div>
        <p className={styles.hint}>
          {lead && <strong className={styles.cause}>{headline.title}</strong>}
          {lead && ' '}
          {headline.hint}
        </p>
        {headline.command && (
          <div className={styles.command}>
            <code className={styles.commandText}>
              <CommandWords command={headline.command} />
            </code>
            <CopyButton
              size="small"
              label={t('developer.failure.copyCommand')}
              confirmsInTooltip
              onCopy={() => host.copyText(headline.command ?? '')}
            />
          </div>
        )}
        {headline.isTool && <p className={styles.note}>{t('developer.failure.toolsNote')}</p>}
        {message && (
          <p className={styles.message}>
            <span className="visually-hidden">{t('developer.failure.message')}</span>
            {message}
          </p>
        )}
        {problems.length > 0 && <ProblemList problems={problems} folder={build.folder} />}
        {log && (
          <Disclosure title={t('developer.failure.log')} level={4} className={styles.logBox}>
            {/* biome-ignore lint/a11y/noNoninteractiveTabindex: it scrolls, so the keyboard must reach it. */}
            <pre className={styles.log} tabIndex={0}>
              {log}
            </pre>
            <CopyButton
              size="small"
              showLabel
              label={t('developer.failure.copyLog')}
              onCopy={() => host.copyText(log)}
            />
          </Disclosure>
        )}
        {onRetry && (
          <div className={styles.actions}>
            <Button size="small" icon={<RotateCw />} isPending={isRetrying} onPress={onRetry}>
              {t('developer.failure.retry')}
            </Button>
          </div>
        )}
      </div>
    </section>
  );
}

/** A command that wraps only between its words, never inside one such as `--toolchain`. */
function CommandWords({ command }: { command: string }) {
  let at = 0;
  return command.split(' ').map((word, index) => {
    const key = at;
    at += word.length + 1;
    return (
      <Fragment key={key}>
        {index > 0 && ' '}
        <span className={styles.word}>{word}</span>
      </Fragment>
    );
  });
}
