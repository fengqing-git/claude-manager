import { ImageDown, ImagePlus } from 'lucide-react';
import { type CSSProperties, type Ref, useMemo } from 'react';
import { Button } from 'react-aria-components';
import type { PictureDrop } from '@/features/accounts/avatar/usePictureDrop';
import { Spinner } from '@/ui/Spinner';
import { panelSurfaces } from './surfaces';
import type { WallpaperLook } from './useWallpaper';
import styles from './WallpaperPreview.module.css';

/** The preview's width; the blur shrinks with it, so it looks as the window will. */
const PREVIEW_WIDTH = 224;

function percent(value: number): string {
  return `${Math.round(value * 1000) / 10}%`;
}

/**
 * A small picture of the window over the wallpaper: its sidebar, page and a card, as thick as
 * the picture makes them. It is the button that chooses a picture, and where a dragged one goes.
 */
export function WallpaperPreview({
  look,
  drop,
  isSaving,
  label,
  previewRef,
  onPress,
}: {
  look: WallpaperLook;
  drop: PictureDrop;
  isSaving: boolean;
  label: string;
  previewRef: Ref<HTMLButtonElement>;
  onPress: () => void;
}) {
  const { picture, theme, dim, blur, fit } = look;
  const tones = picture?.tones;
  const surfaces = useMemo(
    () => (tones ? panelSurfaces(theme, dim, tones) : null),
    [tones, theme, dim],
  );
  const scale = PREVIEW_WIDTH / Math.max(PREVIEW_WIDTH, window.innerWidth);
  const style = {
    '--_blur': `${Math.round(blur * scale * 10) / 10}px`,
    '--_dim': dim / 100,
    ...(surfaces && {
      '--_sidebar': percent(surfaces.sidebar),
      '--_content': percent(surfaces.content),
      '--_card': percent(surfaces.card),
    }),
  } as CSSProperties;
  return (
    <Button
      ref={previewRef}
      className={styles.preview}
      style={style}
      aria-label={label}
      data-fit={fit}
      data-filled={picture !== null || undefined}
      data-armed={drop.isArmed || undefined}
      data-over={drop.isOver || undefined}
      isDisabled={isSaving}
      onPress={onPress}
    >
      <span className={styles.screen} aria-hidden="true">
        {picture && (
          <>
            {fit !== 'fill' && <img className={styles.ambient} src={picture.url} alt="" />}
            <img key={picture.url} className={styles.picture} src={picture.url} alt="" />
            <span className={styles.veil} />
          </>
        )}
        <span className={styles.window}>
          <span className={styles.sidebar}>
            <span className={styles.lights}>
              <i />
              <i />
              <i />
            </span>
            <span className={styles.row} data-selected />
            <span className={styles.row} />
            <span className={styles.row} />
            <span className={styles.row} />
          </span>
          <span className={styles.content}>
            <span className={styles.heading} />
            <span className={styles.card}>
              <span className={styles.line} />
              <span className={styles.line} />
              <span className={styles.line} />
              <span className={styles.bubble} />
            </span>
          </span>
        </span>
        <span className={styles.badge}>
          {isSaving ? <Spinner /> : drop.isArmed ? <ImageDown /> : <ImagePlus />}
        </span>
      </span>
    </Button>
  );
}
