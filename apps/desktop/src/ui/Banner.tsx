import { CircleAlert, Info, TriangleAlert, X } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import styles from './Banner.module.css';
import { classNames } from './classNames';
import { IconButton } from './IconButton';
import { Spinner } from './Spinner';

export interface BannerProps {
  tone?: 'info' | 'warn' | 'danger' | 'progress';
  children: ReactNode;
  actions?: ReactNode;
  onDismiss?: () => void;
  /** In place of the tone's own symbol, for a state that has a better one. */
  icon?: ReactNode;
  className?: string;
}

const icons = {
  info: <Info />,
  warn: <TriangleAlert />,
  danger: <CircleAlert />,
  progress: <Spinner size="small" />,
};

/** A message across the top of a view that stays until the situation changes. */
export function Banner({
  tone = 'info',
  children,
  actions,
  onDismiss,
  icon,
  className,
}: BannerProps) {
  const { t } = useTranslation();
  return (
    <div className={classNames(styles.banner, className)} data-tone={tone} role="status">
      <span className={styles.icon} aria-hidden="true">
        {icon ?? icons[tone]}
      </span>
      <div className={styles.message}>{children}</div>
      {actions && <div className={styles.actions}>{actions}</div>}
      {onDismiss && (
        <IconButton size="small" label={t('common.dismiss')} icon={<X />} onPress={onDismiss} />
      )}
    </div>
  );
}
