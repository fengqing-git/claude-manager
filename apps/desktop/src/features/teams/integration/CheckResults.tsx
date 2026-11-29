import { CircleCheck, CircleMinus, CircleX, Clock } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { TeamCheckOutcome, TeamCheckResult, TeamIntegrationCheck } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { useWhen } from '../words';
import styles from './Integration.module.css';
import { shortCommit } from './integrationModel';
import { checkOutcomeWord, namedTask } from './integrationWords';

const ICONS: Readonly<Record<TeamCheckOutcome, ReactNode>> = {
  passed: <CircleCheck aria-hidden="true" />,
  failed: <CircleX aria-hidden="true" />,
  timed_out: <Clock aria-hidden="true" />,
  did_not_run: <CircleMinus aria-hidden="true" />,
};

/**
 * The branch's latest merge or final checks: when and on which commit, then each check with how
 * it ended; what it printed last opens under it.
 */
export function CheckResults({
  check,
  checkName,
  titleOf,
}: {
  check: TeamIntegrationCheck | undefined;
  checkName: (id: string) => string;
  titleOf: (job: string) => string | undefined;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  if (!check) return null;
  const kind =
    check.when === 'merge' && check.job
      ? t('teamsIntegration.checks.mergeOf', { title: namedTask(check.job, titleOf, t) })
      : t(`teamsIntegration.checks.${check.when}`);
  return (
    <div className={styles.checks}>
      <p className={styles.checksHead}>
        <span className={styles.checksKind}>{kind}</span>
        <span className={styles.checksWhen}>
          {t('teamsIntegration.checks.ran', {
            time: when.clock(check.at),
            commit: shortCommit(check.commit),
          })}
        </span>
      </p>
      {check.results.length === 0 ? (
        <p className={styles.quietLine}>{t('teamsIntegration.checks.none')}</p>
      ) : (
        <ul className={styles.results}>
          {check.results.map((result, index) => (
            // A matrix runs one check on several platforms: the same id can come twice.
            <CheckRow
              // biome-ignore lint/suspicious/noArrayIndexKey: results keep their run order.
              key={`${index}-${result.id}`}
              result={result}
              name={checkName(result.id)}
            />
          ))}
        </ul>
      )}
    </div>
  );
}

function CheckRow({ result, name }: { result: TeamCheckResult; name: string }) {
  const { t } = useTranslation();
  const format = useFormat();
  const outputId = useId();
  const [isOpen, setOpen] = useState(false);
  const took = Date.parse(result.endedAt) - Date.parse(result.startedAt);
  const facts = [
    checkOutcomeWord(result.outcome, t),
    result.exitCode !== undefined && result.outcome !== 'passed'
      ? t('teamsIntegration.checks.exit', { code: result.exitCode })
      : null,
    Number.isFinite(took) && took > 0 ? format.duration(took) : null,
  ].filter((fact): fact is string => fact !== null);
  const hasOutput = result.output.trim() !== '';
  return (
    <li className={styles.result} data-outcome={result.outcome}>
      <div className={styles.resultLine}>
        <span className={styles.resultIcon}>{ICONS[result.outcome]}</span>
        <span className={styles.resultName} title={name}>
          {name}
        </span>
        {name !== result.id && <code className={styles.resultId}>{result.id}</code>}
        <span className={styles.resultFacts}>{facts.join(' · ')}</span>
        {hasOutput && (
          <Button
            size="small"
            variant="plain"
            className={styles.outputToggle}
            aria-expanded={isOpen}
            aria-controls={outputId}
            aria-label={
              isOpen
                ? t('teamsIntegration.checks.hideOutput')
                : t('teamsIntegration.checks.outputLabel', { name })
            }
            onPress={() => setOpen(!isOpen)}
          >
            {isOpen ? t('teamsIntegration.checks.hideOutput') : t('teamsIntegration.checks.output')}
          </Button>
        )}
      </div>
      <div id={outputId}>
        <Collapse isOpen={isOpen && hasOutput}>
          <pre className={styles.output}>{result.output}</pre>
        </Collapse>
      </div>
    </li>
  );
}
