import { useQuery } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { TeamRoleAvatar } from '@/ipc/types';
import { MemberTile } from './MemberTile';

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

/** A card's tile (`MemberTile`) with the picture the daemon keeps for it. */
export function MemberAvatar({ project, member, size, picture, className }: MemberAvatarProps) {
  const { avatar } = member;
  const stored = useMemberPicture(project, member.id, avatar);
  const draft = isLocalPicture(picture) ? picture : undefined;
  const source = draft ?? (avatar.kind === 'image' ? stored : undefined);
  return <MemberTile avatar={avatar} size={size} picture={source} className={className} />;
}
