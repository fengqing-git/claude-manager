import { ImageDown, ImagePlus } from 'lucide-react';
import type { Ref } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { Instance } from '@/ipc/types';
import { AccountAvatar } from './AccountAvatar';
import styles from './AvatarSetting.module.css';
import type { PictureDrop } from './usePictureDrop';

/**
 * The account's avatar at full size, as a button that chooses a new picture. It is where a
 * dragged picture goes: it lights up while files are over the window, more so under the pointer.
 */
export function AvatarWell({
  instance,
  drop,
  wellRef,
  onPress,
}: {
  instance: Pick<Instance, 'id' | 'name' | 'color' | 'avatar'>;
  drop: PictureDrop;
  wellRef: Ref<HTMLButtonElement>;
  onPress: () => void;
}) {
  const { t } = useTranslation();
  return (
    <Button
      ref={wellRef}
      className={styles.well}
      aria-label={t('accountAvatar.change', { name: instance.name })}
      data-armed={drop.isArmed || undefined}
      data-over={drop.isOver || undefined}
      onPress={onPress}
    >
      <AccountAvatar instance={instance} size="xlarge" />
      <span className={styles.veil} aria-hidden="true">
        {drop.isArmed ? <ImageDown /> : <ImagePlus />}
      </span>
    </Button>
  );
}
