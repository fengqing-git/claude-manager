import { useTranslation } from 'react-i18next';
import styles from './Whose.module.css';

/** Stands where the name goes while its sentence is translated. No translation contains it. */
const SLOT = '\uE000';

/**
 * Whose computer a linked window shows, with the name set apart from the app's own words: “這是
 * 「Ada」的電腦”, or “「Ada」的電腦” where `isShort`. Short of room the name is cut and the words
 * around it stay, so the sentence ends as the app means it to, however long a name they chose.
 */
export function Whose({ label, isShort = false }: { label: string; isShort?: boolean }) {
  const { t } = useTranslation();
  const key = isShort ? 'linkedWindow.computer' : 'linkedWindow.whose';
  const [before = '', after = ''] = t(key, { label: SLOT }).split(SLOT);
  return (
    <span className={styles.whose}>
      {before}
      <bdi className={styles.label}>{label}</bdi>
      {after}
    </span>
  );
}
