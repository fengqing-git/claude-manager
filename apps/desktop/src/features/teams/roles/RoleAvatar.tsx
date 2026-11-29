import './teamColors.css';
import type { CSSProperties } from 'react';
import { useTeamRoleImage } from '@/ipc/teamsQueries';
import type { TeamRole } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './RoleAvatar.module.css';
import { RoleIconGlyph } from './roleIcons';

export type RoleAvatarSize = 'xs' | 'small' | 'medium' | 'large' | 'xlarge';

const GLYPH: Readonly<Record<RoleAvatarSize, number>> = {
  xs: 11,
  small: 13,
  medium: 15,
  large: 18,
  xlarge: 24,
};

/** Pictures a draft may show: only images this window made itself, never a remote address. */
const LOCAL_PICTURE = /^data:image\/(png|jpeg|webp);base64,[A-Za-z0-9+/=]+$/;

export function isLocalPicture(picture: string): boolean {
  return LOCAL_PICTURE.test(picture);
}

export interface RoleAvatarProps {
  /** The role's team; any string for a draft that shows `picture`. */
  team: string;
  role: Pick<TeamRole, 'id' | 'avatar'>;
  size?: RoleAvatarSize;
  /** A draft's own picture (`data:image/png|jpeg|webp`), drawn instead of the stored one. */
  picture?: string;
  className?: string;
}

/**
 * A role's tile: its built-in picture on its color's tint, its one or two characters, or the
 * picture the person gave. Decorative: the role's name sits beside it.
 */
export function RoleAvatar({ team, role, size = 'small', picture, className }: RoleAvatarProps) {
  const { avatar } = role;
  const draft = picture !== undefined && isLocalPicture(picture) ? picture : undefined;
  const version = avatar.kind === 'image' && picture === undefined ? avatar.version : undefined;
  const { data: stored } = useTeamRoleImage(team, role.id, version);
  // What the daemon gives is checked the same way: a picture of its own, never an address.
  const kept =
    stored?.dataUrl !== undefined && isLocalPicture(stored.dataUrl) ? stored.dataUrl : undefined;
  const source = draft ?? (version !== undefined ? kept : undefined);
  const color = avatar.kind === 'image' ? 'slate' : avatar.color;
  const style = {
    '--_ink': `var(--team-color-${color}-ink)`,
    '--_text': `var(--team-color-${color}-text)`,
    '--_tint': `var(--team-color-${color}-tint)`,
  } as CSSProperties;
  const isPicture = avatar.kind === 'image' || draft !== undefined;
  return (
    <span
      className={classNames(styles.avatar, className)}
      data-size={size}
      data-kind={isPicture ? 'image' : avatar.kind}
      style={style}
      aria-hidden="true"
    >
      {isPicture ? (
        source ? (
          <img className={styles.picture} src={source} alt="" draggable={false} />
        ) : null
      ) : avatar.kind === 'icon' ? (
        <RoleIconGlyph icon={avatar.icon} size={GLYPH[size]} />
      ) : (
        <span className={styles.text} data-length={Array.from(avatar.text).length}>
          {avatar.text}
        </span>
      )}
    </span>
  );
}
