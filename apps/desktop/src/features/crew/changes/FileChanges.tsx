import { ExternalLink, MessageSquareText, Plus, Trash2 } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { type DiffNotes, DiffView } from '@/features/claudeChat/DiffView';
import type { DiffRow } from '@/features/claudeChat/tools/diffModel';
import { useCrewTaskDiff } from '@/ipc/crewOpsQueries';
import type { CrewDiffFile, CrewProject, CrewTask } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { Spinner } from '@/ui/Spinner';
import { useOpenFile } from '../task/useOpenFile';
import { LoadProblem } from '../ui/LoadProblem';
import { TalkButton } from '../ui/TalkButton';
import { ChangeStat } from './ChangeStat';
import { fileDiffOf, type LineRef, lineKey, lineRef } from './changesModel';
import { doneRevealing, removeComment, saveComment, useTaskChanges } from './changesStore';
import styles from './FileChanges.module.css';
import { LineNote } from './LineNote';
import { useLineRoving } from './useLineRoving';

const lineId = ({ side, line }: LineRef) => `${side}${line}`;

/** One changed file: its lines, each open to a comment. */
export function FileChanges({
  task,
  project,
  file,
}: {
  task: CrewTask;
  project: CrewProject;
  file: CrewDiffFile;
}) {
  const { t } = useTranslation();
  const query = useCrewTaskDiff(task.id, file.path);
  const { comments, reveal } = useTaskChanges(task.id);
  const files = useOpenFile(task, project);
  const [editing, setEditing] = useState<string | null>(null);
  const [unseen, setUnseen] = useState<number | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const roving = useLineRoving(box);
  const hunks = query.data?.path === file.path ? query.data.hunks : undefined;
  const diff = useMemo(() => (hunks ? fileDiffOf(file, hunks) : null), [file, hunks]);

  // Brings a line asked for by name into view, once it is drawn; says when it is not there.
  const wanted = reveal?.path === file.path ? reveal.line : null;
  useEffect(() => {
    if (wanted === null || !hunks) return;
    const button = box.current?.querySelector<HTMLButtonElement>(`[data-line="new${wanted}"]`);
    if (button) {
      button.scrollIntoView?.({ block: 'center' });
      button.focus({ preventScroll: true });
    } else {
      box.current?.focus({ preventScroll: true });
    }
    setUnseen(button ? null : wanted);
    doneRevealing(task.id);
  }, [wanted, hunks, task.id]);

  // The line's button stays as its comment comes and goes: the keyboard returns to it.
  const close = (ref: LineRef) => {
    setEditing(null);
    box.current?.querySelector<HTMLButtonElement>(`[data-line="${lineId(ref)}"]`)?.focus();
  };

  const inFile = Object.values(comments).filter((comment) => comment.path === file.path);
  const shown = new Set(
    diff?.entries.flatMap((entry) => {
      const ref = entry.kind === 'break' ? null : lineRef(file.path, entry);
      return ref ? [lineKey(ref)] : [];
    }),
  );
  const orphans = diff ? inFile.filter((comment) => !shown.has(lineKey(comment))) : [];

  const notes: DiffNotes = {
    label: t('crewTask.changes.column'),
    lead(row: DiffRow) {
      const ref = lineRef(file.path, row);
      if (!ref) return null;
      const key = lineKey(ref);
      const hasComment = comments[key] !== undefined;
      return (
        <button
          type="button"
          className={styles.add}
          data-line={lineId(ref)}
          data-commented={hasComment || undefined}
          tabIndex={-1}
          aria-label={t(
            ref.side === 'old' ? 'crewTask.changes.commentOld' : 'crewTask.changes.commentNew',
            { line: ref.line },
          )}
          onClick={() => setEditing(key)}
        >
          {hasComment ? <MessageSquareText aria-hidden="true" /> : <Plus aria-hidden="true" />}
        </button>
      );
    },
    below(row: DiffRow) {
      const ref = lineRef(file.path, row);
      if (!ref) return null;
      const key = lineKey(ref);
      const comment = comments[key];
      if (!comment && editing !== key) return null;
      return (
        <LineNote
          line={ref.line}
          text={comment?.text}
          isEditing={editing === key}
          onSave={(text) => {
            if (text) saveComment(task.id, { ...ref, quote: row.text, text });
            else removeComment(task.id, ref);
            close(ref);
          }}
          onEdit={() => setEditing(key)}
          onRemove={() => {
            removeComment(task.id, ref);
            close(ref);
          }}
          onCancel={() => close(ref)}
        />
      );
    },
  };

  const path = task.worktree ? `${task.worktree}/${file.path}` : null;
  const isBinary = file.isBinary === true || query.data?.isBinary === true;
  return (
    <div className={styles.file}>
      <div className={styles.head}>
        <span className={styles.status} data-status={file.status}>
          {t(`crewTask.changes.status.${file.status}`)}
        </span>
        <span className={styles.path} title={file.path}>
          <bdi>{file.path}</bdi>
        </span>
        <ChangeStat added={file.added} removed={file.removed} isBinary={isBinary} />
        {path && file.status !== 'deleted' && !isBinary && (
          <IconButton
            label={t('crewTask.changes.openFile')}
            icon={<ExternalLink />}
            size="small"
            onPress={() => files.open(path)}
          />
        )}
        {file.from && (
          <span className={styles.from}>{t('crewTask.changes.renamed', { from: file.from })}</span>
        )}
      </div>
      {unseen !== null && (
        <p className={styles.notice} role="status">
          {t('crewTask.changes.lineNotShown', { line: unseen })}
        </p>
      )}
      {/* biome-ignore lint/a11y/noStaticElementInteractions: the arrow keys walk its buttons. */}
      <div
        ref={box}
        className={styles.body}
        tabIndex={-1}
        onKeyDown={roving.onKeyDown}
        onFocus={roving.onFocus}
      >
        {query.isError ? (
          <LoadProblem
            error={query.error}
            title={t('crewTask.changes.failed')}
            onRetry={() => void query.refetch()}
          />
        ) : !hunks ? (
          <div className={styles.quiet}>
            <Spinner label={t('common.loading')} />
          </div>
        ) : isBinary ? (
          <div className={styles.quiet}>
            <p>{t('crewTask.changes.binary')}</p>
            {path && file.status !== 'deleted' && (
              <Button size="small" onPress={() => files.reveal(path)}>
                {t(isWindows() ? 'common.windows.showInFinder' : 'common.showInFinder')}
              </Button>
            )}
          </div>
        ) : !diff || diff.entries.length === 0 ? (
          <div className={styles.quiet}>
            <p>{t('crewTask.changes.empty')}</p>
          </div>
        ) : (
          <DiffView diff={diff} isBare notes={notes} />
        )}
        {query.data?.isCut && <p className={styles.cut}>{t('crewTask.changes.cut')}</p>}
        {orphans.length > 0 && (
          <section className={styles.orphans} aria-label={t('crewTask.changes.orphan')}>
            <h4>{t('crewTask.changes.orphan')}</h4>
            <ul>
              {orphans.map((comment) => (
                <li key={lineKey(comment)}>
                  <code>{comment.quote}</code>
                  <p>{comment.text}</p>
                  <TalkButton
                    variant="link"
                    size="small"
                    icon={<Trash2 size={12} aria-hidden="true" />}
                    onPress={() => removeComment(task.id, comment)}
                  >
                    {t('common.delete')}
                  </TalkButton>
                </li>
              ))}
            </ul>
          </section>
        )}
      </div>
    </div>
  );
}
