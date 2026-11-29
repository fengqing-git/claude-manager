import { CircleAlert, TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { classNames } from './classNames';
import { Disclosure } from './Disclosure';
import styles from './InlineError.module.css';

export interface InlineErrorProps {
  /** What happened. */
  title: ReactNode;
  /** Why, and how to fix it. */
  hint?: ReactNode;
  /** Shown only under 「詳細資訊」. */
  details?: { code: string; message: string; detail?: string };
  /** Buttons that fix the problem. */
  actions?: ReactNode;
  tone?: 'danger' | 'warn';
  /** Replaces the tone's own icon, for a problem that is waited out rather than fixed. */
  icon?: ReactNode;
  className?: string;
}

/** A problem explained in place, with the buttons that fix it. */
export function InlineError({
  title,
  hint,
  details,
  actions,
  tone = 'danger',
  icon,
  className,
}: InlineErrorProps) {
  const { t } = useTranslation();
  return (
    <div className={classNames(styles.error, className)} data-tone={tone}>
      <span className={styles.icon} aria-hidden="true">
        {icon ?? (tone === 'danger' ? <CircleAlert /> : <TriangleAlert />)}
      </span>
      <div className={styles.body}>
        <p className={styles.title}>{title}</p>
        {hint && <p className={styles.hint}>{hint}</p>}
        {actions && <div className={styles.actions}>{actions}</div>}
        {details && (
          <Disclosure title={t('common.details')} className={styles.details} level={4}>
            <dl className={classNames(styles.detailList, 'selectable')}>
              <dt>{t('common.errorCode')}</dt>
              <dd className="mono">{details.code}</dd>
              <dt>{t('common.errorMessage')}</dt>
              <dd className="mono">{details.message}</dd>
              {details.detail && details.detail !== details.message && (
                <>
                  <dt>{t('common.errorDetail')}</dt>
                  <dd className="mono">{details.detail}</dd>
                </>
              )}
            </dl>
          </Disclosure>
        )}
      </div>
    </div>
  );
}
