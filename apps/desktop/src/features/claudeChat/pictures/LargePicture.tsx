import { Image } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useLinkAccount } from '@/features/accounts/browser/webLinks';
import { useFormat } from '@/lib/useFormat';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ImageViewer } from '../kit/ImageViewer';
import { ICON_SM } from '../kit/icons';
import styles from './LargePicture.module.css';
import { useReadPath } from './readCalls';
import { useSharedPicture } from './useSharedPicture';

interface LargePictureProps {
  /** How large the file was as Claude read it. */
  bytes: number | null;
  /** In its place where whose file it is, or which, is not known. */
  children: ReactNode;
}

/**
 * A picture Claude read whose bytes are not in the conversation: pressed, it is read from the
 * shared folder it is in and opens in the viewer.
 */
export function LargePicture({ bytes, children }: LargePictureProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const account = useLinkAccount();
  const path = useReadPath();
  const { picture, isOpening, open, close } = useSharedPicture(account, path);

  if (account === null || path === null) return children;
  const isChanged = picture !== null && bytes !== null && picture.bytes !== bytes;
  return (
    <>
      <button
        type="button"
        className={styles.open}
        aria-busy={isOpening || undefined}
        onClick={() => void open()}
      >
        <span className={styles.icon}>
          {isOpening ? <DotsSpinner isSmall /> : <Image {...ICON_SM} />}
        </span>
        <span>{t('chat.picture.open')}</span>{' '}
        {bytes !== null && <span className={styles.size}>{format.bytes(bytes)}</span>}
      </button>
      {picture && (
        <ImageViewer
          images={[picture.url]}
          captions={[isChanged ? t('chat.picture.changed') : null]}
          index={0}
          onIndexChange={() => {}}
          onClose={close}
        />
      )}
    </>
  );
}
