import { type CSSProperties, useEffect, useLayoutEffect, useState } from 'react';
import type { WallpaperFit } from '@/ipc/types';
import type { WallpaperPicture } from './picture';
import type { PanelSurfaces } from './surfaces';
import { useWallpaper } from './useWallpaper';
import styles from './WallpaperLayer.module.css';

function percent(value: number): string {
  return `${Math.round(value * 1000) / 10}%`;
}

/** Turns the window's surfaces into tints over the picture while it shows (wallpaper.css). */
function useRootSurfaces(surfaces: PanelSurfaces | null) {
  useLayoutEffect(() => {
    if (!surfaces) return;
    const root = document.documentElement;
    root.dataset.wallpaper = '';
    root.style.setProperty('--wallpaper-sidebar', percent(surfaces.sidebar));
    root.style.setProperty('--wallpaper-content', percent(surfaces.content));
    root.style.setProperty('--wallpaper-card', percent(surfaces.card));
    return () => {
      delete root.dataset.wallpaper;
      for (const name of ['--wallpaper-sidebar', '--wallpaper-content', '--wallpaper-card']) {
        root.style.removeProperty(name);
      }
    };
  }, [surfaces]);
}

/** The pictures on screen: the current one, and the one it is fading in over. */
function useCrossfade(picture: WallpaperPicture | null) {
  const [layers, setLayers] = useState<WallpaperPicture[]>([]);
  useEffect(() => {
    setLayers((current) => {
      if (!picture) return [];
      return current.at(-1)?.url === picture.url ? current : [...current.slice(-1), picture];
    });
  }, [picture]);
  const settle = (url: string) =>
    setLayers((current) => (current.at(-1)?.url === url ? current.slice(-1) : current));
  return { layers, settle };
}

/** One picture, fading in over the one before it when it arrives. */
function Picture({
  picture,
  fit,
  onShown,
}: {
  picture: WallpaperPicture;
  fit: WallpaperFit;
  onShown: () => void;
}) {
  return (
    <div className={styles.picture} onAnimationEnd={onShown}>
      {fit !== 'fill' && (
        <img className={styles.ambient} src={picture.url} alt="" draggable={false} />
      )}
      <img className={styles.image} src={picture.url} alt="" draggable={false} />
    </div>
  );
}

/**
 * The app's wallpaper behind every surface of the main window, dimmed and blurred as the person
 * chose. Drawn only while a picture is ready and nothing asks for solid surfaces.
 */
export function WallpaperLayer() {
  const { picture, fit, dim, blur, surfaces } = useWallpaper();
  const shown = surfaces ? picture : null;
  useRootSurfaces(shown ? surfaces : null);
  const { layers, settle } = useCrossfade(shown);
  if (layers.length === 0) return null;
  const style = {
    '--_blur': `${blur}px`,
    '--_dim': dim / 100,
  } as CSSProperties;
  return (
    <div
      className={styles.layer}
      data-fit={fit}
      data-blurred={blur > 0 || undefined}
      style={style}
      aria-hidden="true"
    >
      {layers.map((layer) => (
        <Picture key={layer.url} picture={layer} fit={fit} onShown={() => settle(layer.url)} />
      ))}
      <div className={styles.veil} />
    </div>
  );
}
