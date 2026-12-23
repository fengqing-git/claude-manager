import { Image } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useLinkAccount } from '@/features/accounts/browser/webLinks';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { useFormat } from '@/lib/useFormat';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ICON_SM } from '../kit/icons';
import styles from './LargePicture.module.css';
import { usePictures } from './PictureStage';
import { useReadPath } from './readCalls';

interface LargePictureProps {
  /** How large the file was as Claude read it. */
  bytes: number | null;
  /** In its place where it cannot be opened: whose file it is, or which, is not known. */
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
  const { open, opening } = usePictures();
  // A window that shows another computer is refused the files of both.
  const isLinked = useLinkedWindow() !== null;

  if (isLinked || account === null || path === null) return children;
  const isOpening = opening?.account === account && opening.path === path;
  return (
    <button
      type="button"
      className={styles.open}
      aria-busy={isOpening || undefined}
      onClick={() => {
        if (!isOpening) open({ account, path, bytes });
      }}
    >
      <span className={styles.icon}>
        {isOpening ? <DotsSpinner isSmall /> : <Image {...ICON_SM} />}
      </span>
      <span>{t('chat.picture.open')}</span>{' '}
      {bytes !== null && <span className={styles.size}>{format.bytes(bytes)}</span>}
    </button>
  );
}
