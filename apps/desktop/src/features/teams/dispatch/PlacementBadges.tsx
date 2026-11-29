import { Flag, Handshake, Lightbulb, Pin, Route, UserCheck } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import styles from './PlacementBadges.module.css';
import { badgeWord, type PlacementBadge } from './words';

const ICONS: Readonly<Record<PlacementBadge['kind'], ReactNode>> = {
  related: <Route aria-hidden="true" />,
  borrowed: <Handshake aria-hidden="true" />,
  lead: <Flag aria-hidden="true" />,
  needsOwner: <Lightbulb aria-hidden="true" />,
  owner: <UserCheck aria-hidden="true" />,
  pinned: <Pin aria-hidden="true" />,
};

/** How a task was placed, as small marks: 相近角色, 借調自調研, 監工自己做, 等你決定, 只給 Codex. */
export function PlacementBadges({
  badges,
  className,
}: {
  badges: readonly PlacementBadge[];
  className?: string;
}) {
  const { t } = useTranslation();
  if (badges.length === 0) return null;
  return (
    <span className={classNames(styles.badges, className)}>
      {badges.map((badge) => (
        <span key={badge.kind} className={styles.badge} data-kind={badge.kind}>
          {ICONS[badge.kind]}
          {badgeWord(badge, t)}
        </span>
      ))}
    </span>
  );
}
