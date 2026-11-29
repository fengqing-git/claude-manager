import type { DaemonClient } from '@/ipc/client';
import { type Tones, tonesOf, UNKNOWN_TONES } from './tones';

/** The wallpaper as this window shows it: decoded once, behind a `blob:` URL. */
export interface WallpaperPicture {
  /** The kept picture's version, as `prefs.wallpaper.version` names it. */
  version: string;
  url: string;
  width: number;
  height: number;
  tones: Tones;
}

/** Each pixel of the measured copy stands for a patch about 1% of the picture across. */
const MEASURE_EDGE = 96;

/** The bytes of a base64 `data:` URL. `fetch` would read one, but the page may not fetch. */
export function bytesOfDataUrl(url: string): Uint8Array {
  const comma = url.indexOf(',');
  if (!url.startsWith('data:') || !url.slice(0, comma).endsWith(';base64')) {
    throw new Error('not a base64 data URL');
  }
  const text = atob(url.slice(comma + 1));
  const bytes = new Uint8Array(text.length);
  for (let index = 0; index < text.length; index += 1) bytes[index] = text.charCodeAt(index);
  return bytes;
}

function canvasOf(width: number, height: number): HTMLCanvasElement {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  return canvas;
}

/**
 * The brightest and darkest patches of a decoded picture. It is halved step by step, so every
 * pixel of the small copy averages the pixels it came from rather than sampling a few.
 */
export function measureTones(image: HTMLImageElement): Tones {
  try {
    let source: CanvasImageSource = image;
    let width = image.naturalWidth;
    let height = image.naturalHeight;
    // 16384 pixels, the largest edge there is, halve to the measured size in eight steps.
    for (let step = 0; step < 16 && width > 0 && height > 0; step += 1) {
      const isSmall = Math.max(width, height) <= MEASURE_EDGE;
      const canvas = canvasOf(
        isSmall ? width : Math.ceil(width / 2),
        isSmall ? height : Math.ceil(height / 2),
      );
      const context = canvas.getContext('2d', { willReadFrequently: isSmall });
      if (!context) return UNKNOWN_TONES;
      context.imageSmoothingQuality = 'high';
      context.drawImage(source, 0, 0, canvas.width, canvas.height);
      if (isSmall) return tonesOf(context.getImageData(0, 0, width, height).data);
      source = canvas;
      width = canvas.width;
      height = canvas.height;
    }
    return UNKNOWN_TONES;
  } catch {
    return UNKNOWN_TONES;
  }
}

/**
 * Reads the wallpaper at `maxEdge`, decodes it and measures it; null when there is none. The
 * caller owns the URL and revokes it once nothing shows the picture.
 */
export async function loadPicture(
  client: DaemonClient,
  maxEdge: number,
): Promise<WallpaperPicture | null> {
  const answer = await client.call('wallpaper.get', { maxEdge });
  if (!answer) return null;
  const blob = new Blob([bytesOfDataUrl(answer.dataUrl).slice()], { type: 'image/jpeg' });
  const url = URL.createObjectURL(blob);
  try {
    const image = new Image();
    image.decoding = 'async';
    image.src = url;
    await image.decode();
    return {
      version: answer.version,
      url,
      width: image.naturalWidth || answer.width,
      height: image.naturalHeight || answer.height,
      tones: measureTones(image),
    };
  } catch (error) {
    URL.revokeObjectURL(url);
    throw error;
  }
}
