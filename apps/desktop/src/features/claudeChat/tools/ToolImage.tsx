import { ImageOff } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ImageViewer } from '../kit/ImageViewer';
import { ICON_XS } from '../kit/icons';
import { imageUrl, releaseImage } from '../kit/imageBlobs';
import { LargePicture } from '../pictures/LargePicture';
import type { ToolDetail } from '../toolDetail';
import styles from './ToolImage.module.css';

type ImageDetail = Extract<ToolDetail, { kind: 'image' }>;

/** Past this the plugin sends no bytes (384 KB, the 512 KiB of base64 it may carry). */
export const MAX_THUMBNAIL_BYTES = 384 * 1024;
const MAX_DATA_CHARS = 524_288;

function blobOf(detail: ImageDetail): Blob | null {
  const { data } = detail;
  if (data === null || data.length > MAX_DATA_CHARS) return null;
  try {
    const binary = atob(data);
    const bytes = new Uint8Array(binary.length);
    for (let index = 0; index < binary.length; index += 1) bytes[index] = binary.charCodeAt(index);
    return new Blob([bytes], { type: detail.mediaType });
  } catch {
    return null;
  }
}

/** The image a Read gave back, small; pressed, it opens in the conversation's image viewer. */
export function ToolImage({ detail, name }: { detail: ImageDetail; name: string }) {
  const { t } = useTranslation();
  const [url, setUrl] = useState<string | null>(null);
  const [isOpen, setIsOpen] = useState(false);

  useEffect(() => {
    const blob = blobOf(detail);
    if (!blob) return;
    const next = imageUrl(blob);
    setUrl(next);
    return () => {
      releaseImage(next);
      setUrl(null);
      setIsOpen(false);
    };
  }, [detail]);

  if (detail.data === null) {
    // Bytes the conversation let go of to save memory are not "too large": the text says enough.
    const isTooLarge = detail.bytes === null || detail.bytes > MAX_THUMBNAIL_BYTES;
    return (
      <LargePicture bytes={detail.bytes}>
        {isTooLarge && (
          <p className={styles.tooLarge}>
            <ImageOff {...ICON_XS} className={styles.icon} />
            <span>{t('chat.toolView.imageTooLarge')}</span>
          </p>
        )}
      </LargePicture>
    );
  }
  if (!url) return null;
  return (
    <>
      <button type="button" className={styles.thumb} onClick={() => setIsOpen(true)}>
        <img
          src={url}
          alt={t('chat.toolView.imageAlt', { name })}
          draggable={false}
          onError={() => setUrl(null)}
        />
        <span className="visually-hidden">{t('chat.image.open')}</span>
      </button>
      {isOpen && (
        <ImageViewer
          images={[url]}
          index={0}
          onIndexChange={() => {}}
          onClose={() => setIsOpen(false)}
        />
      )}
    </>
  );
}
