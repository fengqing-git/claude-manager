import type { Instance } from '@/ipc/types';
import { Avatar, type AvatarProps } from '@/ui/Avatar';
import { useAccountPicture } from './useAccountPicture';

export interface AccountAvatarProps extends Omit<AvatarProps, 'name' | 'color' | 'picture'> {
  instance: Pick<Instance, 'id' | 'name' | 'color' | 'avatar'>;
}

/** An account's avatar: its own picture once read, its initial on its color until then. */
export function AccountAvatar({ instance, ...props }: AccountAvatarProps) {
  const picture = useAccountPicture(instance.id, instance.avatar);
  return <Avatar {...props} name={instance.name} color={instance.color} picture={picture} />;
}
