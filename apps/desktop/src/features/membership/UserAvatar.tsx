import { type CSSProperties, useState } from 'react';
import { COLORS, type Color } from '@/ipc/types';
import { initialOf } from '@/ui/Avatar';
import { classNames } from '@/ui/classNames';
import styles from './UserAvatar.module.css';

export interface UserAvatarProps {
  /** Who it shows; without a picture, the initial of the name (or the email). */
  user: { id: string; email: string; username: string; avatar?: string } | undefined;
  /** Diameter in CSS pixels. */
  size?: number;
  className?: string;
}

/** A stable account color for people without a picture, from their id. */
function hueOf(id: string): Color {
  let hash = 0;
  for (const character of id) hash = (hash * 31 + (character.codePointAt(0) ?? 0)) >>> 0;
  return COLORS[hash % COLORS.length] ?? 'graphite';
}

/**
 * The signed-in person: their picture in a circle, or their initial on a color of their own.
 * Round, so it never reads as one of the (rounded square) Claude accounts. Decorative: the name
 * is always beside it or in the accessible name of what contains it.
 */
export function UserAvatar({ user, size = 22, className }: UserAvatarProps) {
  const [failed, setFailed] = useState<string | null>(null);
  const picture = user?.avatar && user.avatar !== failed ? user.avatar : null;
  const name = user?.username.trim() || user?.email || '';
  const hue = user ? hueOf(user.id) : 'graphite';
  const style = {
    '--_size': `${size}px`,
    '--hue': `var(--hue-${hue})`,
    '--hue-fill': `var(--hue-${hue}-fill)`,
  } as CSSProperties;
  return (
    <span
      className={classNames(styles.avatar, className)}
      data-picture={picture ? true : undefined}
      style={style}
      aria-hidden="true"
    >
      {picture ? (
        <img
          className={styles.picture}
          src={picture}
          alt=""
          draggable={false}
          onError={() => setFailed(picture)}
        />
      ) : (
        name && initialOf(name)
      )}
    </span>
  );
}
