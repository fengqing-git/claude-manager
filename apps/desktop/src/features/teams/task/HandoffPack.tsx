import { Check } from 'lucide-react';
import { type HTMLAttributes, useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { TeamHandoff, TeamJob, TeamProgressItem } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useWhen } from '../words';
import styles from './HandoffPack.module.css';

/** Keys for words that may come twice: the second 「跑測試」 is 「跑測試#2」. */
function keyedByText<T>(items: readonly T[] | undefined, textOf: (item: T) => string) {
  if (!items) return undefined;
  const seen = new Map<string, number>();
  return items.map((item) => {
    const text = textOf(item);
    const count = (seen.get(text) ?? 0) + 1;
    seen.set(text, count);
    return { item, key: count === 1 ? text : `${text}#${count}` };
  });
}

const byKey = (entry: { key: string }) => entry.key;

/** One checklist item: done, under way (by whom), or still to do. */
export function ProgressItem({
  item,
  doer,
  size = 'regular',
  ...row
}: {
  item: TeamProgressItem;
  doer?: string;
  size?: 'regular' | 'small';
} & HTMLAttributes<HTMLLIElement>) {
  const { t } = useTranslation();
  return (
    <li {...row} className={styles.step} data-state={item.state} data-size={size}>
      <span className={styles.check} aria-hidden="true">
        <Check size={size === 'small' ? 9 : 10} strokeWidth={3.2} className={styles.tick} />
        <i className={styles.dot} />
      </span>
      <span>
        <span className="visually-hidden">{t(`teams.pack.state.${item.state}`)}</span>
        {item.text}
        {item.state === 'doing' && doer && (
          <span className={styles.doer}>{t('teams.pack.doing', { name: doer })}</span>
        )}
      </span>
    </li>
  );
}

/**
 * 交接包: what anyone who takes the task over starts from: the goal and its criteria, the steps,
 * the decisions and open questions, the files changed and the latest report. Its lists follow
 * the pack as it grows: a step, a decision or a file that joins opens into place.
 */
export function HandoffPack({
  handoff,
  job,
  isReading = false,
}: {
  handoff: TeamHandoff | undefined;
  job: TeamJob;
  /** The pack is being read for the first time: its shape, not 「還沒有內容」. */
  isReading?: boolean;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const titleId = useId();
  const pack = handoff;
  const steps = useListMotion(
    keyedByText(pack?.progress, (item) => item.text),
    byKey,
  );
  const decisions = useListMotion(
    keyedByText(pack?.decisions, (decision) => decision.text),
    byKey,
  );
  const questions = useListMotion(
    keyedByText(pack?.openQuestions, (question) => question),
    byKey,
  );
  const files = useListMotion(pack?.files, (file) => file.path);
  const isEmpty =
    !pack ||
    (pack.progress.length === 0 &&
      pack.decisions.length === 0 &&
      pack.openQuestions.length === 0 &&
      pack.files.length === 0 &&
      !pack.lastReport &&
      !pack.criteria);
  return (
    <section className={styles.pack} aria-labelledby={titleId} aria-busy={isReading || undefined}>
      <div className={styles.sectionHead}>
        <h3 id={titleId} className={styles.sectionTitle}>
          {t('teams.pack.title')}
        </h3>
        <span className={styles.sectionNote}>
          {pack?.updatedAt
            ? t('teams.pack.updated', { time: when.clock(pack.updatedAt) })
            : t('teams.pack.note')}
        </span>
      </div>
      <div className={styles.kv}>
        <h4 className={styles.cap}>{t('teams.pack.goal')}</h4>
        <p className={styles.kt}>{pack?.criteria ?? pack?.goal ?? job.title}</p>
      </div>
      {isReading ? (
        <div className={styles.skeleton} aria-hidden="true">
          <span className={styles.skelCap} />
          {[72, 64, 80].map((width) => (
            <span key={width} className={styles.skelStep}>
              <span className={styles.skelCheck} />
              <span className={styles.skelLine} style={{ width: `${width}%` }} />
            </span>
          ))}
        </div>
      ) : (
        isEmpty && <p className={styles.kt}>{t('teams.pack.empty')}</p>
      )}
      {steps.entries.length > 0 && (
        <div className={styles.kv}>
          <h4 className={styles.cap}>{t('teams.pack.progress')}</h4>
          <ol className={styles.steps} {...steps.listProps}>
            {steps.entries.map((entry) => (
              <ProgressItem
                key={entry.key}
                item={entry.item.item}
                doer={job.helperName}
                {...steps.rowProps(entry)}
              />
            ))}
          </ol>
        </div>
      )}
      {(decisions.entries.length > 0 || questions.entries.length > 0) && (
        <div className={styles.pair}>
          {decisions.entries.length > 0 && (
            <div className={styles.kv}>
              <h4 className={styles.cap}>{t('teams.pack.decisions')}</h4>
              <ul className={styles.notes} {...decisions.listProps}>
                {decisions.entries.map((entry) => (
                  <li key={entry.key} className={styles.kt} {...decisions.rowProps(entry)}>
                    {entry.item.item.text}
                    {entry.item.item.why && (
                      <span className={styles.why}>{entry.item.item.why}</span>
                    )}
                  </li>
                ))}
              </ul>
            </div>
          )}
          {questions.entries.length > 0 && (
            <div className={styles.kv}>
              <h4 className={styles.cap}>{t('teams.pack.open')}</h4>
              <ul className={styles.notes} {...questions.listProps}>
                {questions.entries.map((entry) => (
                  <li key={entry.key} className={styles.kt} {...questions.rowProps(entry)}>
                    {entry.item.item}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
      {files.entries.length > 0 && (
        <div className={styles.kv}>
          <h4 className={styles.cap}>{t('teams.pack.files')}</h4>
          <ul className={styles.files} {...files.listProps}>
            {files.entries.map((entry) => {
              const file = entry.item;
              return (
                <li key={entry.key} className={styles.file} {...files.rowProps(entry)}>
                  {/* Cut from its start, so the file's own name always shows. */}
                  <span className={styles.path} title={file.path}>
                    <bdi className={styles.pathText}>{file.path}</bdi>
                  </span>
                  {file.added !== undefined && (
                    <span className={styles.added}>
                      <span className="visually-hidden">{t('teams.pack.added')}</span>+{file.added}
                    </span>
                  )}
                  {file.removed !== undefined && (
                    <span className={styles.removed}>
                      <span className="visually-hidden">{t('teams.pack.removed')}</span>−
                      {file.removed}
                    </span>
                  )}
                </li>
              );
            })}
          </ul>
        </div>
      )}
      {pack?.lastReport && (
        <div className={styles.kv}>
          <h4 className={styles.cap}>{t('teams.pack.lastReport')}</h4>
          <p className={styles.kt}>{pack.lastReport}</p>
        </div>
      )}
    </section>
  );
}
