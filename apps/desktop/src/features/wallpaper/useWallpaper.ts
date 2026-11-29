import { useMemo } from 'react';
import { useUiPreferences } from '@/app/uiPreferences';
import { usePreferences } from '@/ipc/queries';
import type { WallpaperFit } from '@/ipc/types';
import { useMediaQuery } from '@/lib/useMediaQuery';
import { type ResolvedTheme, useResolvedTheme } from '@/lib/useResolvedTheme';
import type { WallpaperPicture } from './picture';
import { type PanelSurfaces, panelSurfaces } from './surfaces';
import { useWallpaperPicture } from './useWallpaperPicture';
import { useWallpaperDraft } from './wallpaperDraft';

/** `WallpaperPreferences::default()` in cm-model. */
export const WALLPAPER_DEFAULTS = { dim: 30, blur: 20, fit: 'fill' as WallpaperFit };
export const DIM_RANGE = { min: 0, max: 80 } as const;
export const BLUR_RANGE = { min: 0, max: 40 } as const;

export interface WallpaperLook {
  version: string | null;
  dim: number;
  blur: number;
  fit: WallpaperFit;
  theme: ResolvedTheme;
  picture: WallpaperPicture | null;
  /**
   * The person asked for solid surfaces or stronger contrast (in the app or the system), or the
   * system forces its own colors: the window keeps its usual surfaces.
   */
  isHeldBack: boolean;
  /** How thick each panel over the picture is; null while no picture shows. */
  surfaces: PanelSurfaces | null;
}

/** Whether the system or the app keeps surfaces solid. */
export function useSolidSurfaces(): boolean {
  const { reduceTransparency } = useUiPreferences();
  const reduced = useMediaQuery('(prefers-reduced-transparency: reduce)');
  const contrast = useMediaQuery('(prefers-contrast: more)');
  const forced = useMediaQuery('(forced-colors: active)');
  return reduceTransparency || reduced || contrast || forced;
}

/** The app's wallpaper as this window draws it, sliders' unsaved positions included. */
export function useWallpaper(): WallpaperLook {
  const { data: preferences } = usePreferences();
  const draft = useWallpaperDraft((store) => store.draft);
  const theme = useResolvedTheme();
  const isHeldBack = useSolidSurfaces();
  const saved = preferences?.wallpaper;
  const version = saved?.version ?? null;
  const picture = useWallpaperPicture(version);
  const dim = draft.dim ?? saved?.dim ?? WALLPAPER_DEFAULTS.dim;
  const blur = draft.blur ?? saved?.blur ?? WALLPAPER_DEFAULTS.blur;
  const fit = saved?.fit ?? WALLPAPER_DEFAULTS.fit;
  const tones = picture?.tones;
  const surfaces = useMemo(
    () => (tones && !isHeldBack ? panelSurfaces(theme, dim, tones) : null),
    [tones, isHeldBack, theme, dim],
  );
  return { version, dim, blur, fit, theme, picture, isHeldBack, surfaces };
}
