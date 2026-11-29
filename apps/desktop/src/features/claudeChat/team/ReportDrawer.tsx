import { FileText, TriangleAlert, X } from 'lucide-react';
import { useId } from 'react';
import { Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { accountOf } from '@/features/team/collaborator';
import { useHost } from '@/ipc/DaemonProvider';
import { useTeamReport } from '@/ipc/queries';
import type { TeamChangedFile, TeamJob } from '@/ipc/types';
import { guestFolder } from '../fileLinks';
import { ChatIconButton } from '../kit/ChatButton';
import { ICON_SM } from '../kit/icons';
import { Markdown } from '../Markdown';
import styles from './ReportDrawer.module.css';

function FileRow({
  file,
  job,
  helperName,
}: {
  file: TeamChangedFile;
  job: TeamJob;
  helperName: string;
}) {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const isBinary = file.added === undefined && file.removed === undefined;
  const counts = (
    <span className={styles.counts}>
      {isBinary ? (
        <span className={styles.binary}>{t('team.report.binary')}</span>
      ) : (
        <>
          <span className={styles.added}>+{file.added ?? 0}</span>
          <span className={styles.removed}>−{file.removed ?? 0}</span>
        </>
      )}
    </span>
  );
  // The editor link takes the path as Linux sees it (`/mnt/cm-host/c/…` on Windows).
  const folder = guestFolder(job.worktree);
  // A removed worktree has nothing left to open; the list still says what changed.
  if (job.cleaned || folder === null) {
    return (
      <li className={styles.file}>
        <span className={styles.path}>{file.path}</span>
        {counts}
      </li>
    );
  }
  return (
    <li>
      <button
        type="button"
        className={styles.file}
        aria-label={t('team.report.openFile', { path: file.path, helper: helperName })}
        onClick={() =>
          host
            .openInEditor(accountOf(job), `${folder}/${file.path}`)
            .catch((error: unknown) => showError(error, { instanceId: accountOf(job) }))
        }
      >
        <span className={styles.path}>{file.path}</span>
        {counts}
      </button>
    </li>
  );
}

/**
 * Everything the helper handed back, beside whatever it was opened from: its report, the files
 * it changed (each opens in the editor), its commits, and what it left uncommitted.
 */
export function ReportDrawer({
  job,
  helperName,
  isOpen,
  onOpenChange,
}: {
  job: TeamJob;
  helperName: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}) {
  const { t } = useTranslation();
  const host = useHost();
  const heading = useId();
  const report = useTeamReport(job.id, isOpen);
  const data = report.data;
  return (
    <ModalOverlay
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      isDismissable
      className={styles.overlay}
    >
      <Modal className={styles.drawer}>
        <Dialog className={styles.dialog} aria-labelledby={heading}>
          {({ close }) => (
            <>
              <header className={styles.header}>
                <FileText {...ICON_SM} />
                <div className={styles.titles}>
                  <Heading slot="title" id={heading} className={styles.title}>
                    {t('team.report.title')}
                  </Heading>
                  <p className={styles.subtitle}>
                    {t('team.report.subtitle', { title: job.title, helper: helperName })}
                  </p>
                </div>
                <ChatIconButton
                  label={t('common.close')}
                  keys="Esc"
                  size="small"
                  isMuted
                  icon={<X {...ICON_SM} />}
                  onPress={close}
                />
              </header>
              <div className={styles.body}>
                {report.isPending && <p className={styles.quiet}>{t('team.settings.loading')}</p>}
                {report.isError && <p className={styles.quiet}>{t('team.report.failed')}</p>}
                {data && (
                  <>
                    {data.uncommitted.length > 0 && (
                      <div className={styles.warning} role="note">
                        <TriangleAlert {...ICON_SM} />
                        <div>
                          <p>{t('team.report.uncommitted', { count: data.uncommitted.length })}</p>
                          <pre className={styles.lines}>{data.uncommitted.join('\n')}</pre>
                        </div>
                      </div>
                    )}
                    <section className={styles.section} aria-label={t('team.card.report')}>
                      {data.report.trim() ? (
                        <div className={styles.markdown}>
                          <Markdown
                            text={data.report}
                            onLink={(url) => void host.openExternal(url)}
                            onCopy={(text) => void host.copyText(text)}
                          />
                        </div>
                      ) : (
                        <p className={styles.quiet}>{t('team.report.noReport')}</p>
                      )}
                    </section>
                    <section className={styles.section}>
                      <h3 className={styles.label}>
                        {t('team.report.files', {
                          count: data.files.length || (job.changedFiles ?? 0),
                        })}
                      </h3>
                      {data.files.length === 0 && (job.changedFiles ?? 0) > 0 ? (
                        <p className={styles.quiet}>{t('team.report.filesUnavailable')}</p>
                      ) : data.files.length > 0 ? (
                        <ul className={styles.files}>
                          {data.files.map((file) => (
                            <FileRow
                              key={file.path}
                              file={file}
                              job={job}
                              helperName={helperName}
                            />
                          ))}
                        </ul>
                      ) : (
                        <p className={styles.quiet}>{t('team.report.noFiles')}</p>
                      )}
                      {job.cleaned && data.files.length > 0 && (
                        <p className={styles.quiet}>{t('team.report.cleaned')}</p>
                      )}
                    </section>
                    {data.commits.length > 0 && (
                      <section className={styles.section}>
                        <h3 className={styles.label}>
                          {t('team.report.commits', { count: data.commits.length })}
                        </h3>
                        <ul className={styles.commits}>
                          {data.commits.map((commit) => {
                            const [sha = '', ...subject] = commit.split(' ');
                            return (
                              <li key={commit} className={styles.commit}>
                                <code className={styles.sha}>{sha}</code>
                                <span>{subject.join(' ')}</span>
                              </li>
                            );
                          })}
                        </ul>
                      </section>
                    )}
                  </>
                )}
              </div>
            </>
          )}
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
