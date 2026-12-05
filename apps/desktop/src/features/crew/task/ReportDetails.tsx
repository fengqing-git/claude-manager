import { ChevronRight, FileText, FolderOpen, Globe } from 'lucide-react';
import { type ReactNode, useCallback, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { type FileTarget, fileTarget, webUrl } from '@/features/claudeChat/fileLinks';
import { Markdown } from '@/features/claudeChat/Markdown';
import { useHost } from '@/ipc/DaemonProvider';
import type { CrewProject, CrewReportCard, CrewTask, TeamChangedFile } from '@/ipc/types';
import { baseName, parentPath } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { IconButton } from '@/ui/IconButton';
import { ChangeStat } from '../changes/ChangeStat';
import { splitPath } from '../changes/changesModel';
import { TalkButton } from '../ui/TalkButton';
import styles from './ReportDetails.module.css';
import { deliveredFile, resolveFile } from './reportFiles';
import { shownPath, useOpenFile } from './useOpenFile';

function Part({ label, children }: { label: string; children: ReactNode }) {
  const labelId = useId();
  return (
    <section className={styles.part} aria-labelledby={labelId}>
      <h4 id={labelId} className={styles.label}>
        {label}
      </h4>
      {children}
    </section>
  );
}

/**
 * What was delivered with a report, files or pages, each opened or shown where it is. A file
 * outside the project is only named.
 */
function Delivered({
  named,
  repository,
  folders,
  canOpen,
  onOpen,
  onReveal,
  onLink,
}: {
  named: readonly string[];
  repository: string | undefined;
  folders: readonly string[];
  canOpen: (path: string) => boolean;
  onOpen: (path: string, line?: number) => void;
  onReveal: (path: string) => void;
  onLink: (url: string) => void;
}) {
  const { t } = useTranslation();
  const revealLabel = t(isWindows() ? 'common.windows.showInFinder' : 'common.showInFinder');
  const openLabel = (name: string) =>
    t('crewTask.report.named', { action: t('crewTask.report.open'), name });
  return (
    <ul className={styles.delivered}>
      {named.map((entry) => {
        const url = webUrl(entry);
        const file = url ? null : deliveredFile(entry, repository);
        const name = url ?? baseName(file?.path ?? entry);
        const isInside = file !== null && canOpen(file.path);
        const folder = file ? shownPath(parentPath(file.path), folders) : '';
        return (
          <li key={entry} className={styles.item} title={file?.path ?? entry}>
            {url ? (
              <Globe className={styles.glyph} aria-hidden="true" />
            ) : (
              <FileText className={styles.glyph} aria-hidden="true" />
            )}
            <span className={styles.itemWords}>
              <span className={styles.itemName}>{name}</span>
              {file && (
                <span className={styles.itemFolder}>
                  {isInside ? folder : t('crewTask.report.outsideFolder', { folder })}
                </span>
              )}
            </span>
            {(url || isInside) && (
              <TalkButton
                size="small"
                aria-label={openLabel(name)}
                onPress={() => (url ? onLink(url) : file && onOpen(file.path, file.line))}
              >
                {t('crewTask.report.open')}
              </TalkButton>
            )}
            {file && isInside && (
              <IconButton
                label={t('crewTask.report.named', { action: revealLabel, name })}
                icon={<FolderOpen />}
                size="small"
                onPress={() => onReveal(file.path)}
              />
            )}
          </li>
        );
      })}
    </ul>
  );
}

/** The files it changed; each opens in the 改動 view while it is still there. */
function Changed({
  files,
  onShow,
}: {
  files: readonly TeamChangedFile[];
  onShow: ((path: string) => void) | null;
}) {
  const { t } = useTranslation();
  return (
    <ul className={styles.files} aria-label={t('crew.report.files')}>
      {files.map((file) => {
        const { folder, name } = splitPath(file.path);
        const row = (
          <>
            <span className={styles.path}>
              <span className={styles.folder}>{folder}</span>
              {name}
            </span>
            <ChangeStat added={file.added} removed={file.removed} />
          </>
        );
        return (
          <li key={file.path} title={file.path}>
            {onShow ? (
              <button
                type="button"
                className={styles.file}
                title={t('crewTask.report.openChanges')}
                onClick={() => onShow(file.path)}
              >
                {row}
                <ChevronRight className={styles.go} aria-hidden="true" />
              </button>
            ) : (
              <span className={styles.file}>{row}</span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/** What a report holds beyond its conclusion, in the order a reader needs it. */
export function ReportDetails({
  project,
  repository,
  task,
  card,
  full,
  files,
  onShowChanges,
}: {
  project: CrewProject;
  /** The folder its goal works in, where delivered files are. */
  repository: string | undefined;
  task: CrewTask;
  card: CrewReportCard | undefined;
  /** The whole report, when it says more than the conclusion. */
  full: string | undefined;
  files: readonly TeamChangedFile[];
  onShowChanges: (path: string, line?: number) => void;
}) {
  const { t } = useTranslation();
  const host = useHost();
  const openWebLink = useOpenWebLink();
  const openLink = useCallback((url: string) => openWebLink(url), [openWebLink]);
  const copy = useCallback((text: string) => void host.copyText(text), [host]);
  const { open, reveal, canOpen } = useOpenFile(task, project, repository);
  const base = task.worktree ?? repository;
  const openTarget = useCallback(
    (target: FileTarget) => {
      const found = resolveFile(target.path, files, base, repository);
      if (found?.changed) onShowChanges(found.path, target.line);
      else if (found) open(found.path, target.line);
    },
    [files, base, repository, onShowChanges, open],
  );
  const evidence = card?.evidence ?? [];
  const delivered = card?.files ?? [];
  const isLed = Boolean(card?.nextStep || card?.forLead || evidence.length || delivered.length);

  return (
    <div className={styles.details}>
      {card?.nextStep && (
        <Part label={t('crewTask.report.nextStep')}>
          <p className={styles.words}>{card.nextStep}</p>
        </Part>
      )}
      {card?.forLead && (
        <Part label={t('crewTask.report.forLead')}>
          <p className={styles.words}>{card.forLead}</p>
        </Part>
      )}
      {evidence.length > 0 && (
        <Part label={t('crewTask.report.evidence')}>
          <ul className={styles.evidence}>
            {evidence.map((item) => {
              const url = webUrl(item);
              const target = url ? null : fileTarget(item, { strict: false });
              const found = target && resolveFile(target.path, files, base, repository);
              const isLink =
                url !== null || (found !== null && (found.changed || canOpen(found.path)));
              return (
                <li key={item}>
                  {isLink ? (
                    <button
                      type="button"
                      className={styles.link}
                      onClick={() => (url ? openLink(url) : target && openTarget(target))}
                    >
                      {item}
                    </button>
                  ) : (
                    item
                  )}
                </li>
              );
            })}
          </ul>
        </Part>
      )}
      {delivered.length > 0 && (
        <Part label={t('crewTask.report.delivered')}>
          <Delivered
            named={delivered}
            repository={repository}
            folders={project.folders}
            canOpen={canOpen}
            onOpen={open}
            onReveal={reveal}
            onLink={openLink}
          />
        </Part>
      )}
      {full &&
        (isLed ? (
          <Part label={t('crewTask.report.full')}>
            <div className={styles.report}>
              <Markdown text={full} onLink={openLink} onPath={openTarget} onCopy={copy} />
            </div>
          </Part>
        ) : (
          <div className={styles.report}>
            <Markdown text={full} onLink={openLink} onPath={openTarget} onCopy={copy} />
          </div>
        ))}
      {files.length > 0 && (
        <Part label={t('crew.report.files')}>
          <Changed files={files} onShow={task.changes ? onShowChanges : null} />
        </Part>
      )}
    </div>
  );
}
