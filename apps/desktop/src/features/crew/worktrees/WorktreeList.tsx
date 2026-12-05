import { FolderGit2, Trash2 } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewWorktrees } from '@/ipc/crewOpsQueries';
import type { CrewWorktreeEntry } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { tildePath } from '@/lib/paths';
import { useFormat, useNow } from '@/lib/useFormat';
import { Chip } from '@/ui/Chip';
import { IconButton } from '@/ui/IconButton';
import { Spinner } from '@/ui/Spinner';
import { LoadProblem } from '../ui/LoadProblem';
import { useWhen } from '../useWhen';
import { RemoveWorktree } from './RemoveWorktree';
import styles from './Worktrees.module.css';
import { isInUse, isWorthSaying, totalBytes, worktreeName } from './worktreeModel';

function Row({
  entry,
  isMeasuring,
  now,
  onRemove,
}: {
  entry: CrewWorktreeEntry;
  isMeasuring: boolean;
  now: number;
  onRemove: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const when = useWhen();
  const name = worktreeName(entry);
  const sub = [
    t(`crewPanels.worktrees.state.${entry.state}`),
    entry.branch,
    entry.changedAt && when.ago(entry.changedAt, now),
  ].filter(Boolean);
  return (
    <div className={styles.row} data-state={entry.state}>
      <FolderGit2 className={styles.icon} aria-hidden="true" />
      <div className={styles.text}>
        <span className={styles.name} title={tildePath(entry.path)}>
          {name}
        </span>
        <span className={styles.sub}>{sub.join(' · ')}</span>
      </div>
      {isWorthSaying(entry) && <Chip variant="warn">{t('crewPanels.worktrees.unmerged')}</Chip>}
      <span className={styles.size}>
        {entry.bytes !== undefined ? format.bytes(entry.bytes) : isMeasuring ? '…' : '—'}
      </span>
      <span className={styles.action}>
        {!isInUse(entry) && (
          <IconButton
            label={t('crewPanels.worktrees.removeOf', { name })}
            icon={<Trash2 />}
            size="small"
            onPress={onRemove}
          />
        )}
      </span>
    </div>
  );
}

/** Every worktree of the project, what its task is doing, and the room it takes. */
export function WorktreeList({ project }: { project: string }) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(60_000);
  const worktrees = useCrewWorktrees(project);
  const items = worktrees.data?.items ?? [];
  const isMeasuring = worktrees.data?.isMeasuring ?? false;
  const rows = useListMotion(worktrees.data?.items, (entry) => entry.path);
  const [removing, setRemoving] = useState<CrewWorktreeEntry | null>(null);
  const titleId = useId();
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <div className={styles.head}>
        <h3 id={titleId} className={styles.title}>
          {t('crewPanels.worktrees.list')}
        </h3>
        <span className={styles.total} role="status">
          {isMeasuring ? (
            <>
              <Spinner size="small" />
              {t('crewPanels.worktrees.measuring')}
            </>
          ) : (
            items.length > 0 &&
            t('crewPanels.worktrees.total', {
              count: items.length,
              size: format.bytes(totalBytes(items)),
            })
          )}
        </span>
      </div>
      {worktrees.error && !worktrees.data ? (
        <LoadProblem
          error={worktrees.error}
          title={t('crewPanels.worktrees.unread')}
          onRetry={() => void worktrees.refetch()}
        />
      ) : worktrees.isPending ? (
        <div className={styles.loading}>
          <Spinner label={t('common.loading')} />
        </div>
      ) : rows.entries.length === 0 ? (
        <p className={styles.none}>{t('crewPanels.worktrees.none')}</p>
      ) : (
        <ul className={styles.list} aria-labelledby={titleId} {...rows.listProps}>
          {rows.entries.map((each) => (
            <li key={each.key} className={styles.item} {...rows.rowProps(each)}>
              <Row
                entry={each.item}
                isMeasuring={isMeasuring}
                now={now}
                onRemove={() => setRemoving(each.item)}
              />
            </li>
          ))}
        </ul>
      )}
      {removing && (
        <RemoveWorktree project={project} entry={removing} onClose={() => setRemoving(null)} />
      )}
    </section>
  );
}
