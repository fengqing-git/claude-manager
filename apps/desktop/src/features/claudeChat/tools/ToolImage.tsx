import { ImageOff } from 'lucide-react';
import { type ReactNode, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ICON_XS } from '../kit/icons';
import { imageBlob, imageUrl, releaseImage } from '../kit/imageBlobs';
import { LargePicture } from '../pictures/LargePicture';
import { usePictures } from '../pictures/PictureStage';
import type { ToolDetail } from '../toolDetail';
import styles from './ToolImage.module.css';

type ImageDetail = Extract<ToolDetail, { kind: 'image' }>;

/** Past this the plugin sends no bytes (384 KB, the 512 KiB of base64 it may carry). */
const MAX_THUMBNAIL_BYTES = 384 * 1024;
const MAX_DATA_CHARS = 524_288;

function blobOf(data: string, mediaType: string): Blob | null {
  try {
    const binary = atob(data);
    const bytes = new Uint8Array(binary.length);
    for (let index = 0; index < binary.length; index += 1) bytes[index] = binary.charCodeAt(index);
    return new Blob([bytes], { type: mediaType });
  } catch {
    return null;
  }
}

/** The image a Read gave back, small; pressed, it opens in the conversation's image viewer. */
export function ToolImage({
  detail,
  name,
  children,
}: {
  detail: ImageDetail;
  name: string;
  /** In the place of an image that is neither here any more nor to be found again. */
  children?: ReactNode;
}) {
  const { t } = useTranslation();
  const { show } = usePictures();
  const { mediaType, bytes } = detail;
  const data = detail.data !== null && detail.data.length <= MAX_DATA_CHARS ? detail.data : null;
  const [url, setUrl] = useState<string | null>(null);
  // Its bytes are no image, as of a file only half written when Claude read it.
  const [isBroken, setIsBroken] = useState(false);

  useEffect(() => {
    if (data === null) return;
    const blob = blobOf(data, mediaType);
    const next = blob && imageUrl(blob);
    setUrl(next);
    setIsBroken(next === null);
    return () => {
      if (next !== null) releaseImage(next);
      setUrl(null);
      setIsBroken(false);
    };
  }, [data, mediaType]);

  if (data === null || isBroken) {
    // Bytes the conversation let go of to save memory are not "too large".
    const isTooLarge = bytes === null || bytes > MAX_THUMBNAIL_BYTES;
    const reason = isBroken
      ? t('chat.image.broken')
      : isTooLarge && t('chat.toolView.imageTooLarge');
    return (
      <LargePicture bytes={bytes}>
        {reason ? (
          <p className={styles.missing}>
            <ImageOff {...ICON_XS} className={styles.icon} />
            <span>{reason}</span>
          </p>
        ) : (
          children
        )}
      </LargePicture>
    );
  }
  if (!url) return null;
  const open = () => {
    const picture = imageBlob(url);
    if (picture) show(picture);
  };
  return (
    <button type="button" className={styles.thumb} onClick={open}>
      <img
        src={url}
        alt={t('chat.toolView.imageAlt', { name })}
        draggable={false}
        onError={() => setIsBroken(true)}
      />
      <span className="visually-hidden">{t('chat.image.open')}</span>
    </button>
  );
}
