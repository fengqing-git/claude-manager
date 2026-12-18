import { Monitor } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import styles from './LinkedBar.module.css';
import { Whose } from './Whose';

/**
 * Whose computer it is, along the top of each window of that computer's Claude Desktop or Google
 * Chrome: there from the window's first moment to its last, above what the other computer draws
 * and out of its reach. It is the window's title bar too, and needs nothing but the app's words:
 * neither the query cache nor the router.
 */
export function LinkedBar({ label }: { label: string }) {
  const { t } = useTranslation();
  const sentence = t('linkedWindow.whose', { label });
  return (
    <section className={styles.bar} aria-label={sentence} title={sentence} data-tauri-drag-region>
      <Monitor className={styles.icon} aria-hidden="true" />
      <Whose label={label} isShort />
    </section>
  );
}
