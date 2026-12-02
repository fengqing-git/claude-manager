import './memberColors.css';
import { useQuery } from '@tanstack/react-query';
import type { CSSProperties } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { TeamRoleAvatar } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './MemberAvatar.module.css';
import { MemberIconGlyph } from './memberIcons';

/** Pictures drawn here: only images this window or the daemon made, never an address. */
const LOCAL_PICTURE = /^data:image\/(png|jpeg|webp);base64,[A-Za-z0-9+/=]+$/;

export function isLocalPicture(picture: string | undefined): picture is string {
  return picture !== undefined && LOCAL_PICTURE.test(picture);
}

/** A card's stored picture, while its avatar is one. */
function useMemberPicture(project: string, member: string, avatar: TeamRoleAvatar) {
  const daemon = useDaemon();
  const version = avatar.kind === 'image' ? avatar.version : undefined;
  const { data } = useQuery({
    queryKey: queryKeys.crewMemberImage(project, member, version ?? ''),
    queryFn: () => daemon.call('crew.memberImage', { project, member }),
    enabled: version !== undefined && project !== '',
    staleTime: Number.POSITIVE_INFINITY,
  });
  return isLocalPicture(data?.dataUrl) ? data.dataUrl : undefined;
}

export interface MemberAvatarProps {
  project: string;
  member: { id: string; avatar: TeamRoleAvatar };
  /** The tile's side, in pixels. */
  size?: number;
  /** A picture not kept yet (`data:image/…`), drawn instead of the stored one. */
  picture?: string;
  className?: string;
}

/**
 * A card's tile: its built-in picture on its color's tint, its one or two characters, or the
 * person's own picture. Decorative: the name sits beside it.
 */
export function MemberAvatar({
  project,
  member,
  size = 26,
  picture,
  className,
}: MemberAvatarProps) {
  const { avatar } = member;
  const stored = useMemberPicture(project, member.id, avatar);
  const draft = isLocalPicture(picture) ? picture : undefined;
  const source = draft ?? (avatar.kind === 'image' ? stored : undefined);
  const isPicture = avatar.kind === 'image' || draft !== undefined;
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
        source && <img className={styles.picture} src={source} alt="" draggable={false} />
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
