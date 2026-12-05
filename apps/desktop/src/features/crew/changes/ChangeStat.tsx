import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import styles from './ChangeStat.module.css';

/** Lines added and removed, or that a file is binary and has none. */
export function ChangeStat({
  added,
  removed,
  isBinary = false,
  className,
}: {
  added?: number | undefined;
  removed?: number | undefined;
  isBinary?: boolean | undefined;
  className?: string | undefined;
}) {
  const { t } = useTranslation();
  if (isBinary || added === undefined) {
    return <span className={classNames(styles.binary, className)}>{t('crew.report.binary')}</span>;
  }
  return (
    <span className={classNames(styles.stat, className)}>
      <span className={styles.plus}>+{added}</span>
      <span className={styles.minus}>−{removed ?? 0}</span>
    </span>
  );
}
