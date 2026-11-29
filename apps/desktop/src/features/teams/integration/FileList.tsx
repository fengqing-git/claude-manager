import { useTranslation } from 'react-i18next';
import styles from './Integration.module.css';

/** Most paths a list shows before it counts the rest. */
const SHOWN = 6;

/** Paths in monospace, one per line, each whole on hover; the rest counted. */
export function FileList({ files, total }: { files: readonly string[]; total?: number }) {
  const { t } = useTranslation();
  const shown = files.slice(0, SHOWN);
  const more = Math.max(total ?? files.length, files.length) - shown.length;
  return (
    <ul className={styles.files}>
      {shown.map((file) => (
        <li key={file} className={styles.file} title={file}>
          {file}
        </li>
      ))}
      {more > 0 && (
        <li className={styles.moreFiles}>{t('teamsIntegration.files.more', { count: more })}</li>
      )}
    </ul>
  );
}
