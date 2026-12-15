import { CodeXml, Gem, type LucideIcon, ShieldCheck } from 'lucide-react';
import { Focusable } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import { Tooltip } from '@/ui/Tooltip';
import type { DeveloperTier } from '../types';
import styles from './badges.module.css';

export type BadgeSize = 'small' | 'medium';

export const DEVELOPER_ICONS: Record<DeveloperTier, LucideIcon> = {
  official: ShieldCheck,
  partner: Gem,
  regular: CodeXml,
};

export interface DeveloperBadgeProps {
  tier: DeveloperTier;
  /** `small` in lists and cards, `medium` at the head of a plugin's page. */
  size?: BadgeSize;
  /** In the tab order, as at the head of a plugin's page; in lists the pointer alone opens it. */
  isTabbable?: boolean;
  /** The tooltip names the identity before saying what it means, as at a page's head. */
  isDetailed?: boolean;
  className?: string;
}

/**
 * Who made a plugin. Each identity has its own icon, word and fill, so the three read apart
 * without colour; a tooltip says what the identity means, and screen readers hear 「開發者：官方」.
 */
export function DeveloperBadge({
  tier,
  size = 'small',
  isTabbable = false,
  isDetailed = false,
  className,
}: DeveloperBadgeProps) {
  const { t } = useTranslation();
  // A standing this version doesn't know reads as the plain one.
  const known: DeveloperTier = Object.hasOwn(DEVELOPER_ICONS, tier) ? tier : 'regular';
  const Icon = DEVELOPER_ICONS[known];
  const word = t(`store.badge.tier.${known}`);
  const hint = t(`store.badge.tierHint.${known}`);
  const content = isDetailed ? (
    <span className={styles.tip}>
      <span className={styles.tipHead} data-tier={known}>
        <Icon aria-hidden="true" />
        {t(`store.badge.tierTitle.${known}`)}
      </span>
      <span className={styles.tipText}>{hint}</span>
    </span>
  ) : (
    hint
  );
  return (
    <Tooltip content={content} placement={isDetailed ? 'bottom start' : 'top'}>
      <Focusable excludeFromTabOrder={!isTabbable}>
        <span
          role="img"
          aria-label={t('store.badge.developer', { tier: word })}
          className={classNames(styles.developer, className)}
          data-tier={known}
          data-size={size}
        >
          <Icon aria-hidden="true" />
          {word}
        </span>
      </Focusable>
    </Tooltip>
  );
}
