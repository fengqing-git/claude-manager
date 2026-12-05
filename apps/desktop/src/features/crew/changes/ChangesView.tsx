import { ChevronLeft } from 'lucide-react';
import { useEffect, useId, useMemo, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewTaskDiff } from '@/ipc/crewOpsQueries';
import type { CrewDiffFile, CrewProject, CrewTask } from '@/ipc/types';
import { Spinner } from '@/ui/Spinner';
import { LoadProblem } from '../ui/LoadProblem';
import { TalkButton } from '../ui/TalkButton';
import { ChangeStat } from './ChangeStat';
import styles from './ChangesView.module.css';
import { doneRevealing, selectFile, useTaskChanges } from './changesStore';
import { FileChanges } from './FileChanges';
import { FileList } from './FileList';
import { SendBackBar } from './SendBackBar';

const NO_FILES: readonly CrewDiffFile[] = [];

/**
 * What a task changed, in the middle column over its conversation: the files beside the picked
 * one's lines, each open to a comment, and the comments sent back together. Escape goes back.
 */
export function ChangesView({
  task,
  project,
  onClose,
}: {
  task: CrewTask;
  project: CrewProject;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  const title = useRef<HTMLHeadingElement>(null);
  const list = useCrewTaskDiff(task.id);
  const { path, reveal, comments } = useTaskChanges(task.id);
  const files = list.data?.files ?? NO_FILES;
  const file = files.find((each) => each.path === path) ?? files[0];
  const counts = useMemo(() => {
    const counted = new Map<string, number>();
    for (const comment of Object.values(comments)) {
      counted.set(comment.path, (counted.get(comment.path) ?? 0) + 1);
    }
    return counted;
  }, [comments]);
  const added = files.reduce((sum, each) => sum + (each.added ?? 0), 0);
  const removed = files.reduce((sum, each) => sum + (each.removed ?? 0), 0);

  // Opened on a line, that line takes the keyboard instead of the title.
  const opensAtLine = useRef(reveal !== null);
  useEffect(() => {
    if (!opensAtLine.current) title.current?.focus({ preventScroll: true });
  }, []);
  // Asked for a file that is not listed, such as one a review only read.
  const missing =
    path !== null && list.data && !files.some((each) => each.path === path) ? path : null;
  useEffect(() => {
    if (missing === null || reveal === null) return;
    title.current?.focus({ preventScroll: true });
    doneRevealing(task.id);
  }, [missing, reveal, task.id]);

  return (
    <section
      className={styles.view}
      aria-labelledby={titleId}
      onKeyDown={(event) => {
        if (event.key !== 'Escape' || event.defaultPrevented) return;
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }}
    >
      <header className={styles.head}>
        <TalkButton
          size="small"
          className={styles.back}
          icon={<ChevronLeft size={14} strokeWidth={2} aria-hidden="true" />}
          onPress={onClose}
        >
          {t('crewTask.changes.back')}
        </TalkButton>
        <h3 id={titleId} ref={title} className={styles.title} tabIndex={-1}>
          {t('crewTask.changes.title')}
        </h3>
        {files.length > 0 && (
          <span className={styles.total}>
            <span>{t('crewTask.changes.files', { count: files.length })}</span>
            <ChangeStat added={added} removed={removed} />
          </span>
        )}
      </header>
      {/* A list cut short cannot tell that a file did not change. */}
      {missing !== null && !list.data?.isCut && (
        <p className={styles.notice} role="status">
          {t('crewTask.changes.noSuchFile', { file: missing })}
        </p>
      )}
      <div className={styles.body}>
        {list.isError ? (
          <LoadProblem
            error={list.error}
            title={t('crewTask.changes.failed')}
            onRetry={() => void list.refetch()}
          />
        ) : list.isPending ? (
          <div className={styles.quiet}>
            <Spinner label={t('common.loading')} />
          </div>
        ) : !file ? (
          <p className={styles.quiet}>{t('crewTask.changes.none')}</p>
        ) : (
          <div className={styles.panes}>
            <div className={styles.list}>
              <FileList
                files={files}
                selected={file.path}
                comments={counts}
                onSelect={(next) => selectFile(task.id, next)}
              />
            </div>
            <FileChanges key={file.path} task={task} project={project} file={file} />
          </div>
        )}
      </div>
      {list.data?.isCut && <p className={styles.cut}>{t('crewTask.changes.cut')}</p>}
      {files.length > 0 && <SendBackBar task={task} files={files} />}
    </section>
  );
}
