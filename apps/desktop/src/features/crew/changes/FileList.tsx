import { MessageSquare } from 'lucide-react';
import { ListBox, ListBoxItem } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewDiffFile } from '@/ipc/types';
import { ChangeStat } from './ChangeStat';
import { splitPath } from './changesModel';
import styles from './FileList.module.css';

/** The files a task changed; the one picked is shown beside. */
export function FileList({
  files,
  selected,
  comments,
  onSelect,
}: {
  files: readonly CrewDiffFile[];
  selected: string;
  /** How many comments each file holds, not sent yet. */
  comments: ReadonlyMap<string, number>;
  onSelect: (path: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <ListBox
      aria-label={t('crewTask.changes.list')}
      className={styles.files}
      selectionMode="single"
      selectionBehavior="replace"
      disallowEmptySelection
      selectedKeys={[selected]}
      onSelectionChange={(keys) => {
        const [path] = keys === 'all' ? [] : [...keys];
        if (path !== undefined) onSelect(String(path));
      }}
    >
      {files.map((file) => {
        const { folder, name } = splitPath(file.path);
        const count = comments.get(file.path) ?? 0;
        return (
          <ListBoxItem
            key={file.path}
            id={file.path}
            textValue={file.path}
            className={styles.file}
            data-status={file.status}
          >
            <span className={styles.top}>
              <span className={styles.name} title={file.path}>
                {name}
              </span>
              {count > 0 && (
                <span className={styles.comments}>
                  <MessageSquare aria-hidden="true" />
                  <span aria-hidden="true">{count}</span>
                  <span className="visually-hidden">
                    {t('crewTask.changes.commentCount', { count })}
                  </span>
                </span>
              )}
            </span>
            <span className={styles.bottom}>
              <span className={styles.status}>{t(`crewTask.changes.status.${file.status}`)}</span>
              <span className={styles.folder} title={folder}>
                <bdi>{folder}</bdi>
              </span>
              <ChangeStat added={file.added} removed={file.removed} isBinary={file.isBinary} />
            </span>
          </ListBoxItem>
        );
      })}
    </ListBox>
  );
}
