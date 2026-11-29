import { useQuery } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceAvatar, InstanceId } from '@/ipc/types';

/** Pictures no longer shown leave the cache after this; each one is a few hundred KB. */
const UNUSED_MS = 10 * 60_000;

/**
 * The account's picture as a `data:` URL, read once per version (`Instance.avatar`); null while
 * it has none, before it is read, or when reading it failed. A newer version keeps the older
 * picture on screen until it arrives.
 */
export function useAccountPicture(instance: InstanceId, version: string | null): string | null {
  const client = useDaemon();
  const { data } = useQuery<InstanceAvatar | null>({
    queryKey: queryKeys.instanceAvatar(instance, version ?? ''),
    queryFn: () => client.call('instance.avatar', { instance }),
    enabled: version !== null,
    gcTime: UNUSED_MS,
    placeholderData: (previous, previousQuery) =>
      previousQuery?.queryKey[1] === instance ? previous : undefined,
  });
  return version === null ? null : (data?.dataUrl ?? null);
}
