import { TriangleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { diskName } from '@/i18n/diskText';
import { useDiskLocations } from '@/ipc/queries';
import type { DiskMissing, DiskPlaceView, InstanceView } from '@/ipc/types';
import styles from './DeleteLater.module.css';

/**
 * In a dialog that deletes sandboxes: the disks that are missing, whose files can only go once
 * they are back. `view` is the account being deleted; without it, everything is.
 */
export function DeleteLater({ view }: { view?: InstanceView }) {
  const { t } = useTranslation();
  const { data } = useDiskLocations({ fresh: true });
  if (!data) return null;
  const oldDisk = view?.status.oldDisk;
  const isConcerned = (place: DiskPlaceView) =>
    !view ||
    (place.path === oldDisk?.path && !oldDisk.isUsedElsewhere) ||
    place.accounts.some(({ instance }) => instance === view.instance.id);
  const say = ({ cause, path }: DiskMissing) =>
    t(cause === 'notConnected' ? 'disks.deleteLater' : 'disks.deleteLaterClosed', {
      drive: diskName(path, t),
    });
  const lines = new Set(
    [data.default, ...data.locations].flatMap((place) =>
      place.missing && isConcerned(place) ? [say(place.missing)] : [],
    ),
  );
  return [...lines].map((line) => (
    <p key={line} className={styles.line}>
      <TriangleAlert aria-hidden="true" />
      <span>{line}</span>
    </p>
  ));
}
