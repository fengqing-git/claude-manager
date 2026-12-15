import { useQuery } from '@tanstack/react-query';
import { currentLanguage } from '@/i18n';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { StoreListing } from '../types';
import { storeKeys } from './storeKeys';

const SHOWN = 3;
const NONE: readonly StoreListing[] = [];

/** The developer's other plugins, most installed first, for 「同一位開發者」. */
export function usePublisherPlugins(publisher: string, except: string): readonly StoreListing[] {
  const client = useDaemon();
  const language = currentLanguage();
  const { data } = useQuery({
    queryKey: storeKeys.publisher(publisher, language),
    queryFn: () => client.call('store.catalog', { publisher, language }),
    staleTime: 5 * 60_000,
    gcTime: 10 * 60_000,
    retry: false,
  });
  if (!data) return NONE;
  return data.items.filter((item) => item.slug !== except).slice(0, SHOWN);
}
