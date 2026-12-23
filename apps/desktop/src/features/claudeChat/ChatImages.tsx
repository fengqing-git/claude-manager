import { ImageOff } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import styles from './ChatImages.module.css';
import type { SavedImages } from './chatModel';
import { useSavedImages } from './history/useSavedImages';
import { ImageViewer } from './kit/ImageViewer';
import { ICON_SM } from './kit/icons';
import { stillWhenUnseen } from './kit/stillWhenUnseen';
import { noteShape, shapeOf } from './transcript/imageShapes';

const NO_IMAGES: readonly string[] = [];

/**
 * A message's images, above its text: one at a fixed width in its own proportions, several as even
 * tiles. Pressing one opens it large; those of a saved session load here.
 */
export function ChatImages({
  tabId,
  images = NO_IMAGES,
  saved,
}: {
  tabId: string;
  images?: readonly string[];
  saved?: SavedImages | undefined;
}) {
  const { t } = useTranslation();
  const slots = useSavedImages(tabId, saved);
  const [openUrl, setOpenUrl] = useState<string | null>(null);
  const urls = [...images, ...slots.flatMap((slot) => (slot.state === 'ready' ? [slot.url] : []))];
  const openIndex = openUrl === null ? -1 : urls.indexOf(openUrl);

  if (images.length === 0 && slots.length === 0) return null;
  const thumb = (url: string) => (
    <button
      key={url}
      type="button"
      className={styles.thumb}
      aria-label={t('chat.image.open')}
      onClick={() => setOpenUrl(url)}
    >
      <img
        src={url}
        alt=""
        draggable={false}
        {...shapeOf(tabId, url)}
        onLoad={(event) => noteShape(tabId, url, event.currentTarget)}
      />
    </button>
  );
  return (
    <div
      className={styles.images}
      data-layout={images.length + slots.length > 1 ? 'tiles' : 'single'}
    >
      {images.map(thumb)}
      {slots.map((slot) => {
        if (slot.state === 'ready') return thumb(slot.url);
        if (slot.state === 'failed') {
          return (
            <button key={slot.key} type="button" className={styles.failed} onClick={slot.retry}>
              <ImageOff {...ICON_SM} />
              {t('chat.image.unavailable')}
            </button>
          );
        }
        return (
          <span
            key={slot.key}
            ref={stillWhenUnseen}
            className={styles.loading}
            aria-hidden="true"
          />
        );
      })}
      {openIndex >= 0 && (
        <ImageViewer
          images={urls}
          index={openIndex}
          onIndexChange={(index) => setOpenUrl(urls[index] ?? null)}
          onClose={() => setOpenUrl(null)}
        />
      )}
    </div>
  );
}
