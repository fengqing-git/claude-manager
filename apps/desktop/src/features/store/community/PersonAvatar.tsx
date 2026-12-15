import { UserAvatar } from '@/features/membership/UserAvatar';
import type { StoreMember } from '@/ipc/types';

/**
 * A member of the store: their pictures can't be had, so the first character of their name on
 * a color of their own, round like every person's.
 */
export function PersonAvatar({
  member,
  size,
  className,
}: {
  member: StoreMember;
  size: number;
  className?: string;
}) {
  return (
    <UserAvatar
      user={{ id: member.id, email: '', username: member.name }}
      size={size}
      className={className}
    />
  );
}
