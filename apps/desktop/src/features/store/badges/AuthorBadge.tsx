import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import styles from './badges.module.css';
import type { BadgeSize } from './DeveloperBadge';

/**
 * Follows the name on the developer's own comments and replies under their plugin; `children`
 * says it another way, as 「作者已回覆」.
 */
export function AuthorBadge({
  size = 'small',
  className,
  children,
}: {
  size?: BadgeSize;
  className?: string;
  children?: string;
}) {
  const { t } = useTranslation();
  return (
    <span className={classNames(styles.author, className)} data-size={size}>
      {children ?? t('store.badge.author')}
    </span>
  );
}
