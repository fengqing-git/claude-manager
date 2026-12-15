import { useStoreImage } from '@/features/store/data/useStoreImage';
import { initialOf } from '@/ui/Avatar';
import { Spinner } from '@/ui/Spinner';
import styles from './Profile.module.css';

export interface ProfilePictureProps {
  name: string;
  /** Where the store serves the picture, for `store.image`. */
  avatar: string | null;
  /** A picture is being sent or taken off. */
  isBusy?: boolean;
}

/**
 * The developer's picture as the store's plugin pages show it, larger: the first character of
 * their name until it comes or without one.
 */
export function ProfilePicture({ name, avatar, isBusy = false }: ProfilePictureProps) {
  const image = useStoreImage(avatar);
  return (
    <span className={styles.picture} data-picture={image.src ? true : undefined} aria-hidden="true">
      {image.src ? (
        <img key={image.src} className={styles.image} src={image.src} alt="" draggable={false} />
      ) : (
        initialOf(name)
      )}
      {isBusy && (
        <span className={styles.busy}>
          <Spinner size="small" />
        </span>
      )}
    </span>
  );
}
