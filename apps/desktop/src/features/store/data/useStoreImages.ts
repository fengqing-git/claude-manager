import { useQueries } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import { imageSource } from './imageSource';
import { storeKeys } from './storeKeys';
import { SCREENSHOT_MEMORY } from './useStoreImage';

export interface StoreImageState {
  src: string | undefined;
  isError: boolean;
}

/** Several store pictures at once, sharing each path's one fetch with `useStoreImage`. */
export function useStoreImages(paths: readonly string[]): StoreImageState[] {
  const client = useDaemon();
  return useQueries({
    queries: paths.map((path) => ({
      queryKey: storeKeys.image(path),
      queryFn: () => client.call('store.image', { path }),
      retry: false,
      gcTime: SCREENSHOT_MEMORY,
    })),
    combine: (results) =>
      results.map((result) => {
        const src = imageSource(result.data?.dataUrl);
        return { src, isError: result.isError || (result.isSuccess && src === undefined) };
      }),
  });
}
