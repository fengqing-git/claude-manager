import { Folder } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { folderProblem } from '@/features/folders/problems';
import type { FolderView } from '@/ipc/types';
import { baseName, parentPath, tildePath } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import styles from './FolderLabel.module.css';

/** What a folder row says beyond its name: a problem the folder has, or why it can't be picked. */
export function useFolderNote(): (folder: FolderView | null) => string | null {
  const { t } = useTranslation();
  const windows = isWindows();
  return (folder) => {
    const problem = folder ? folderProblem(folder, windows) : null;
    if (!problem) return null;
    if (problem.since) return t('folders.states.unreachable');
    return windows && problem.kind === 'inaccessible'
      ? t('folders.states.windows.inaccessible')
      : t(`folders.states.${problem.kind}`);
  };
}

/** The words a folder row is read out as: where it is, and its note. */
export function useFolderWords(): (path: string, note: string | null) => string {
  const { t } = useTranslation();
  return (path, note) =>
    note ? `${tildePath(path)}${t('common.listSeparator')}${note}` : tildePath(path);
}

/** A folder in a picker: its name, where it is, and a short note when it is off. */
export function FolderLabel({ path, note = null }: { path: string; note?: string | null }) {
  return (
    <span className={styles.folder}>
      <Folder className={styles.icon} aria-hidden="true" />
      <span className={styles.name}>{baseName(path)}</span>
      <span className={styles.where}>{tildePath(parentPath(path))}</span>
      {note && <span className={styles.note}>{note}</span>}
    </span>
  );
}
