import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useDiskLocations } from '@/ipc/queries';
import { joinedCjk } from '@/lib/format';
import { tildePath } from '@/lib/paths';
import { isDefaultPlace } from './places';

/** Sentences about a place by its path; the default one goes by name, not by its long path. */
export function usePlaceText() {
  const { t } = useTranslation();
  const { data: places } = useDiskLocations();
  return useMemo(() => {
    const isDefault = (path: string) => isDefaultPlace(places, path);
    return {
      name: (path: string) => (isDefault(path) ? t('disks.defaultPlace') : tildePath(path)),
      now: (path: string) =>
        isDefault(path)
          ? t('disks.move.fromDefault')
          : joinedCjk(t('disks.move.from', { path: tildePath(path) })),
      to: (path: string) =>
        isDefault(path)
          ? t('disks.move.toDefault')
          : joinedCjk(t('disks.move.to', { path: tildePath(path) })),
      moving: (path: string) =>
        isDefault(path)
          ? t('disks.account.movingDefault')
          : joinedCjk(t('disks.account.moving', { path: tildePath(path) })),
      done: (name: string, path: string) =>
        isDefault(path)
          ? t('disks.move.doneDefault', { name })
          : joinedCjk(t('disks.move.done', { name, path: tildePath(path) })),
    };
  }, [places, t]);
}
