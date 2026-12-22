import { ChevronLeft, PanelRightClose } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import styles from './BackWords.module.css';

/**
 * The words on the way out of what is open in the right column: `to`, what is behind it, or null
 * where nothing is, as the column is hidden and goes with it. It is not called closing: a task and
 * a thread can be closed for good right beside it.
 */
export function BackWords({ to, className }: { to: string | null; className?: string }) {
  const { t } = useTranslation();
  return (
    <>
      {to === null ? (
        <PanelRightClose size={15} strokeWidth={1.85} className={styles.hide} aria-hidden="true" />
      ) : (
        <ChevronLeft size={15} strokeWidth={2} aria-hidden="true" />
      )}
      <span className={className}>{to ?? t('crew.columns.hide')}</span>
    </>
  );
}
