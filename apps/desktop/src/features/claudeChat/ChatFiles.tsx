import { File as FileIcon } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { SentFile } from './attachmentNote';
import styles from './ChatFiles.module.css';
import { ICON_SM } from './kit/icons';

/** A message's files, above its text: each by its name, with the whole path on hover. */
export function ChatFiles({ files }: { files: readonly SentFile[] }) {
  const { t } = useTranslation();
  if (files.length === 0) return null;
  return (
    <ul className={styles.files} aria-label={t('chat.file.attached')}>
      {files.map((file) => (
        <li key={file.path} className={styles.file} title={file.path}>
          <FileIcon {...ICON_SM} />
          <span className={styles.name}>{file.name}</span>
        </li>
      ))}
    </ul>
  );
}
