import { AppWindow, type LucideIcon, UserRound } from 'lucide-react';
import type { Ref } from 'react';
import { Focusable } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import { Tooltip } from '@/ui/Tooltip';
import type { PluginKind } from '../types';
import styles from './badges.module.css';
import type { BadgeSize } from './DeveloperBadge';

export const KIND_ICONS: Record<PluginKind, LucideIcon> = {
  app: AppWindow,
  account: UserRound,
};

export interface KindTagProps {
  kind: PluginKind;
  size?: BadgeSize;
  /** Only the icon, when the row is short of room; the word moves to the tooltip. */
  isCompact?: boolean;
  isTabbable?: boolean;
  className?: string;
  ref?: Ref<HTMLSpanElement>;
}

/** What a plugin installs into: the app as a whole, or chosen accounts. Never coloured. */
export function KindTag({
  kind,
  size = 'small',
  isCompact = false,
  isTabbable = false,
  className,
  ref,
}: KindTagProps) {
  const { t } = useTranslation();
  const Icon = KIND_ICONS[kind];
  const word = t(`store.badge.kind.${kind}`);
  const hint = t(`store.badge.kindHint.${kind}`);
  return (
    <Tooltip
      content={isCompact ? t('store.badge.kindTip', { kind: word, hint }) : hint}
      placement="top"
    >
      <Focusable excludeFromTabOrder={!isTabbable}>
        <span
          ref={ref}
          role="img"
          aria-label={word}
          className={classNames(styles.kind, className)}
          data-kind={kind}
          data-size={size}
          data-compact={isCompact || undefined}
        >
          <Icon aria-hidden="true" />
          {!isCompact && word}
        </span>
      </Focusable>
    </Tooltip>
  );
}
