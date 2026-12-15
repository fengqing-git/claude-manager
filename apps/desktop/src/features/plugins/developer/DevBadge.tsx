import { Hammer } from 'lucide-react';
import { Focusable } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import { Tooltip } from '@/ui/Tooltip';
import styles from './DevBadge.module.css';

export interface DevBadgeProps {
  /** `small` in lists, `medium` at the head of a panel. */
  size?: 'small' | 'medium';
  /** In the tab order, as at the head of the install panel; in lists the pointer alone opens it. */
  isTabbable?: boolean;
  className?: string;
}

/**
 * 「開發中」, where a store plugin has its developer's badge: a plugin loaded from a folder on
 * this computer. Its own icon, word and dashed edge tell it from the three developer badges.
 */
export function DevBadge({ size = 'small', isTabbable = false, className }: DevBadgeProps) {
  const { t } = useTranslation();
  const word = t('developer.badge.label');
  return (
    <Tooltip content={t('developer.badge.hint')} placement="top">
      <Focusable excludeFromTabOrder={!isTabbable}>
        <span
          role="img"
          aria-label={word}
          className={classNames(styles.badge, className)}
          data-size={size}
        >
          <Hammer aria-hidden="true" />
          {word}
        </span>
      </Focusable>
    </Tooltip>
  );
}
