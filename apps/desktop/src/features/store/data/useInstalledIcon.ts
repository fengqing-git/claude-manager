import { useQuery } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import { imageSource } from './imageSource';
import { storeKeys } from './storeKeys';

/**
 * An installed plugin's icon, read by the background service from its package: there even
 * when the store can't be reached. Only for `<img>`.
 */
export function useInstalledIcon(plugin: string | null) {
  const client = useDaemon();
  const { data, isPending } = useQuery({
    queryKey: storeKeys.installedIcon(plugin ?? ''),
    queryFn: () => client.call('plugin.icon', { plugin: plugin ?? '' }),
    enabled: plugin !== null,
    retry: false,
    select: (image) => imageSource(image.dataUrl) ?? null,
  });
  return { src: data ?? undefined, isLoading: plugin !== null && isPending };
}
