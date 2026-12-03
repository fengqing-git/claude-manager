import { Check, ChevronRight, FileDiff, X } from 'lucide-react';
import { useCallback, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { Markdown } from '@/features/claudeChat/Markdown';
import { useCrewTask } from '@/ipc/crewQueries';
import { useHost } from '@/ipc/DaemonProvider';
import type { CrewTask, TeamChangedFile } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat } from '@/lib/useFormat';
import { oneLine } from '../model/taskWords';
import styles from './ReportCard.module.css';

/** `a/b/c.rs` as its folder and its name. */
function splitPath(path: string): { folder: string; name: string } {
  const cut = path.lastIndexOf('/');
  return { folder: path.slice(0, cut + 1), name: path.slice(cut + 1) };
}

function Files({ files }: { files: readonly TeamChangedFile[] }) {
  const { t } = useTranslation();
  return (
    <ul className={styles.files} aria-label={t('crew.report.files')}>
      {files.map((file) => {
        const { folder, name } = splitPath(file.path);
        return (
          <li key={file.path} className={styles.file} title={file.path}>
            <span className={styles.path}>
              <span className={styles.folder}>{folder}</span>
              {name}
            </span>
            {file.added === undefined ? (
              <span className={styles.binary}>{t('crew.report.binary')}</span>
            ) : (
              <span className={styles.stat}>
                <span data-sign="plus">+{file.added}</span>
                <span data-sign="minus">−{file.removed ?? 0}</span>
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/**
 * What a task reported, over its box: how it ended and its first words in one line, the whole
 * report and the files it changed when opened.
 */
export function ReportCard({ task }: { task: CrewTask }) {
  const { t } = useTranslation();
  const format = useFormat();
  const host = useHost();
  const panel = useId();
  // Over for good, the report is what there is to read.
  const [isOpen, setIsOpen] = useState(task.state === 'closed');
  const { data: detail } = useCrewTask(task.id);
  const openWebLink = useOpenWebLink();
  const openLink = useCallback((url: string) => openWebLink(url), [openWebLink]);
  const copy = useCallback((text: string) => void host.copyText(text), [host]);
  const isFailed = task.outcome === 'failed';
  const summary = oneLine(task.summary);
  const { changes } = task;
  const files = detail?.files ?? [];
  const report = detail?.report ?? task.summary;
  return (
    <section className={styles.card} data-failed={isFailed || undefined}>
      <h3 className={styles.headLine}>
        <button
          type="button"
          className={styles.head}
          aria-expanded={isOpen}
          aria-controls={panel}
          onClick={() => setIsOpen(!isOpen)}
        >
          <span className={styles.mark} aria-hidden="true">
            {isFailed ? <X /> : <Check />}
          </span>
          <span className={styles.words}>
            <span className={styles.title}>
              {t(isFailed ? 'crew.report.failed' : 'crew.report.done')}
            </span>
            {summary && !isOpen && <span className={styles.summary}>{summary}</span>}
          </span>
          {changes && (
            <span className={styles.changes}>
              <FileDiff aria-hidden="true" />
              <span>{format.number(changes.files)}</span>
              <span data-sign="plus">+{format.number(changes.insertions)}</span>
              <span data-sign="minus">−{format.number(changes.deletions)}</span>
              <span className="visually-hidden">
                {t('crew.report.changes', {
                  files: changes.files,
                  added: changes.insertions,
                  removed: changes.deletions,
                })}
              </span>
            </span>
          )}
          <ChevronRight
            className={styles.chevron}
            data-open={isOpen || undefined}
            aria-hidden="true"
          />
        </button>
      </h3>
      <div id={panel}>
        <Collapse isOpen={isOpen}>
          <div className={styles.body}>
            {report && (
              <div className={styles.report}>
                <Markdown text={report} onLink={openLink} onCopy={copy} />
              </div>
            )}
            {files.length > 0 && <Files files={files} />}
          </div>
        </Collapse>
      </div>
    </section>
  );
}
