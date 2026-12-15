import { ChevronLeft, ChevronRight, ImageOff } from 'lucide-react';
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ImageViewer } from '@/features/claudeChat/kit/ImageViewer';
import { useStoreImages } from '../data/useStoreImages';
import styles from './ScreenshotStrip.module.css';

const GAP = 16;
/** The track's own padding, which keeps shadows and focus rings from being cut off. */
const PAD = 6;

interface Position {
  page: number;
  pages: number;
  canBack: boolean;
  canForward: boolean;
}

const START: Position = { page: 0, pages: 1, canBack: false, canForward: false };

/** One row of screenshots and the gap after it. */
function stepOf(track: HTMLElement): number {
  return track.clientWidth - 2 * PAD + GAP;
}

function positionOf(track: HTMLElement): Position {
  const { scrollLeft, scrollWidth, clientWidth } = track;
  const step = stepOf(track);
  const pages = Math.max(1, Math.ceil((scrollWidth - 2 * PAD + GAP) / step - 0.01));
  const atEnd = scrollLeft + clientWidth >= scrollWidth - 1;
  return {
    page: atEnd ? pages - 1 : Math.round(scrollLeft / step),
    pages,
    canBack: scrollLeft > 1,
    canForward: !atEnd,
  };
}

export interface ScreenshotStripProps {
  paths: readonly string[];
  /** What the publisher says each one shows, in the same order; `null` for one without. */
  captions?: readonly (string | null)[];
  name: string;
}

/**
 * The plugin's screenshots, three to a row and scrolled a row at a time, each over what its
 * publisher says it shows. Each opens large, where it can be zoomed and the others stepped
 * through, its caption with it.
 */
export function ScreenshotStrip({ paths, captions = [], name }: ScreenshotStripProps) {
  const { t } = useTranslation();
  const captionId = useId();
  const track = useRef<HTMLUListElement>(null);
  const images = useStoreImages(paths);
  const [position, setPosition] = useState<Position>(START);
  const [open, setOpen] = useState<number | null>(null);

  const measure = useCallback(() => {
    if (track.current) setPosition(positionOf(track.current));
  }, []);
  useEffect(() => {
    const element = track.current;
    if (!element) return;
    measure();
    let frame = 0;
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(measure);
    };
    element.addEventListener('scroll', onScroll, { passive: true });
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure);
    observer?.observe(element);
    return () => {
      cancelAnimationFrame(frame);
      element.removeEventListener('scroll', onScroll);
      observer?.disconnect();
    };
  }, [measure]);

  const turn = (direction: 1 | -1) => {
    const element = track.current;
    if (!element) return;
    element.scrollBy({ left: direction * stepOf(element), behavior: 'smooth' });
  };

  const loaded = images.flatMap((image, index) => (image.src ? [{ src: image.src, index }] : []));
  const viewing = open === null ? -1 : loaded.findIndex((image) => image.index === open);
  const captionOf = (index: number) => captions[index]?.trim() || null;
  const isCaptioned = paths.some((_, index) => captionOf(index) !== null);

  return (
    <section
      className={styles.strip}
      data-captioned={isCaptioned || undefined}
      aria-label={t('store.shots.label', { name })}
    >
      <ul ref={track} className={styles.track}>
        {paths.map((path, index) => {
          const image = images[index];
          const caption = captionOf(index);
          return (
            <li key={path} className={styles.item}>
              <Button
                className={styles.shot}
                aria-label={t('store.shots.open', { index: index + 1, count: paths.length })}
                aria-describedby={caption ? `${captionId}-${index}` : undefined}
                isDisabled={!image?.src}
                onPress={() => setOpen(index)}
              >
                {image?.src ? (
                  <img className={styles.image} src={image.src} alt="" draggable={false} />
                ) : image?.isError ? (
                  <ImageOff className={styles.broken} aria-hidden="true" />
                ) : null}
              </Button>
              {isCaptioned && (
                <p id={`${captionId}-${index}`} className={styles.caption}>
                  {caption}
                </p>
              )}
            </li>
          );
        })}
      </ul>
      {position.pages > 1 && (
        <>
          <Button
            className={styles.nav}
            data-side="back"
            data-shown={position.canBack || undefined}
            aria-label={t('store.shots.back')}
            excludeFromTabOrder
            isDisabled={!position.canBack}
            onPress={() => turn(-1)}
          >
            <ChevronLeft aria-hidden="true" />
          </Button>
          <Button
            className={styles.nav}
            data-side="forward"
            data-shown={position.canForward || undefined}
            aria-label={t('store.shots.forward')}
            excludeFromTabOrder
            isDisabled={!position.canForward}
            onPress={() => turn(1)}
          >
            <ChevronRight aria-hidden="true" />
          </Button>
          <div className={styles.dots} aria-hidden="true">
            {Array.from({ length: position.pages }, (_, page) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: one dot per row of screenshots.
              <i key={page} data-current={page === position.page || undefined} />
            ))}
          </div>
        </>
      )}
      {viewing >= 0 && (
        <ImageViewer
          images={loaded.map((image) => image.src)}
          captions={loaded.map((image) => captionOf(image.index))}
          index={viewing}
          onIndexChange={(index) => setOpen(loaded[index]?.index ?? null)}
          onClose={() => setOpen(null)}
        />
      )}
    </section>
  );
}
