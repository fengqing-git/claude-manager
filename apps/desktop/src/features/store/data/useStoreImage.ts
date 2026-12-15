import { useQuery } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import { imageSource } from './imageSource';
import { storeKeys } from './storeKeys';

export const SCREENSHOT_MEMORY = 5 * 60_000;

/**
 * A store picture as a `data:` address, fetched once per path by the background service: the
 * store wants the member's sign-in, so the page never loads it itself. Only for `<img>`.
 */
export function useStoreImage(path: string | null, kind: 'icon' | 'screenshot' = 'icon') {
  const client = useDaemon();
  const { data, isError, isPending } = useQuery({
    queryKey: storeKeys.image(path ?? ''),
    queryFn: () => client.call('store.image', { path: path ?? '' }),
    enabled: path !== null,
    retry: false,
    select: (image) => imageSource(image.dataUrl) ?? null,
    // Icons are small and shown everywhere; large screenshots leave memory soon after.
    gcTime: kind === 'screenshot' ? SCREENSHOT_MEMORY : Number.POSITIVE_INFINITY,
  });
  return {
    src: data ?? undefined,
    isError: path === null || isError || data === null,
    isLoading: path !== null && isPending,
  };
}
