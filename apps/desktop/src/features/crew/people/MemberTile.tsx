import './memberColors.css';
import type { CSSProperties } from 'react';
import type { TeamRoleAvatar } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './MemberAvatar.module.css';
import { MemberIconGlyph } from './memberIcons';

export interface MemberTileProps {
  avatar: TeamRoleAvatar;
  /** The tile's side, in pixels. */
  size?: number;
  /** The person's own picture (`data:image/…`), drawn instead of the icon or characters. */
  picture?: string;
  className?: string;
}

/**
 * A card's tile: its built-in picture on its color's tint, its one or two characters, or the
 * person's own picture. Decorative: the name sits beside it.
 */
export function MemberTile({ avatar, size = 26, picture, className }: MemberTileProps) {
  const isPicture = avatar.kind === 'image' || picture !== undefined;
  const color = avatar.kind === 'image' ? 'slate' : avatar.color;
  return (
    <span
      className={classNames(styles.avatar, className)}
      data-kind={isPicture ? 'image' : avatar.kind}
      style={
        {
          '--_size': `${size}px`,
          '--_ink': `var(--member-${color}-ink)`,
          '--_text': `var(--member-${color}-text)`,
          '--_tint': `var(--member-${color}-tint)`,
        } as CSSProperties
      }
      aria-hidden="true"
    >
      {isPicture ? (
        picture && <img className={styles.picture} src={picture} alt="" draggable={false} />
      ) : avatar.kind === 'icon' ? (
        <MemberIconGlyph icon={avatar.icon} size={Math.round(size * 0.48)} />
      ) : (
        <span className={styles.text} data-length={Array.from(avatar.text).length}>
          {avatar.text}
        </span>
      )}
    </span>
  );
}
