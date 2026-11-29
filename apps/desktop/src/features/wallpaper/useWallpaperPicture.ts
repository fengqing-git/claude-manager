import { type QueryClient, useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import { loadPicture, type WallpaperPicture } from './picture';
import { useSizeClass } from './sizeClass';

/** A picture no window shows any more is let go after this, and its decoded copy with it. */
const UNUSED_MS = 30_000;

const watched = new WeakSet<QueryClient>();

/** Revokes a picture's URL when its cache entry goes, so the decoded image can be freed. */
function releaseDropped(client: QueryClient) {
  if (watched.has(client)) return;
  watched.add(client);
  client.getQueryCache().subscribe((event) => {
    if (event.type !== 'removed' || event.query.queryKey[0] !== 'wallpaper') return;
    const picture = event.query.state.data as WallpaperPicture | null | undefined;
    if (picture) URL.revokeObjectURL(picture.url);
  });
}

/**
 * The wallpaper `version` names, at this screen's size class: read and decoded once for every
 * view of this window. A newer version keeps the older picture until it is ready, so the swap
 * never shows nothing in between; null without a wallpaper or when it can't be read.
 */
export function useWallpaperPicture(version: string | null): WallpaperPicture | null {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const maxEdge = useSizeClass();
  useEffect(() => releaseDropped(queryClient), [queryClient]);
  const { data } = useQuery<WallpaperPicture | null>({
    queryKey: queryKeys.wallpaper(version ?? '', maxEdge),
    queryFn: () => loadPicture(client, maxEdge),
    enabled: version !== null,
    staleTime: Number.POSITIVE_INFINITY,
    gcTime: UNUSED_MS,
    retry: 1,
    placeholderData: (previous) => previous,
  });
  return version === null ? null : (data ?? null);
}
