import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import styles from './FieldCount.module.css';

/** A field's hint, with how much of its limit the text takes; past the limit the count is red. */
export function HintWithCount({
  hint,
  count,
  limit,
}: {
  hint?: ReactNode;
  count: number;
  limit: number;
}) {
  const { t } = useTranslation();
  return (
    <span className={styles.help}>
      {hint && <span className={styles.hint}>{hint}</span>}
      <span className={styles.count} data-over={count > limit || undefined}>
        {t('developer.count', { count, limit })}
      </span>
    </span>
  );
}
