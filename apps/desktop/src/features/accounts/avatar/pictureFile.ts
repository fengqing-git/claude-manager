// What an account's picture may be (`instance.setAvatar`), read from its first bytes: a name or a
// type can say anything, and a dropped file has neither.
import type { CropRect } from '@/features/avatarCrop/avatarCrop';
import { apiError } from '@/ipc/errors';
import type { ApiError } from '@/ipc/types';

/** The largest file the background service takes, as it is (before base64). */
export const MAX_PICTURE_BYTES = 10 * 1024 * 1024;

/**
 * The background service reads PNG, JPEG, WebP and GIF itself; HEIC and AVIF only a web view
 * may decode (WebKit does), and they are sent as a PNG of the chosen square.
 */
export type PictureKind = 'png' | 'jpeg' | 'webp' | 'gif' | 'heic' | 'avif';

export const SERVICE_READS: ReadonlySet<PictureKind> = new Set(['png', 'jpeg', 'webp', 'gif']);

/** What the file panel offers. */
export const PICTURE_ACCEPT = [
  'image/png',
  'image/jpeg',
  'image/webp',
  'image/gif',
  'image/heic',
  'image/heif',
  '.heic',
  '.heif',
].join(',');

/** The side of the PNG a web-view-only picture becomes: twice what the avatar keeps. */
const RASTER_SIDE = 1024;

const HEIF_BRANDS = new Set(['heic', 'heix', 'hevc', 'hevx', 'heim', 'heis', 'mif1', 'msf1']);

function ascii(bytes: Uint8Array, start: number, length: number): string {
  return String.fromCharCode(...bytes.subarray(start, start + length));
}

/** The picture format a file's first bytes announce, if it is one an avatar may be. */
export function pictureKindOf(bytes: Uint8Array): PictureKind | null {
  const starts = (...signature: number[]) => signature.every((value, at) => bytes[at] === value);
  if (starts(0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a)) return 'png';
  if (starts(0xff, 0xd8, 0xff)) return 'jpeg';
  if (ascii(bytes, 0, 6) === 'GIF87a' || ascii(bytes, 0, 6) === 'GIF89a') return 'gif';
  if (ascii(bytes, 0, 4) === 'RIFF' && ascii(bytes, 8, 4) === 'WEBP') return 'webp';
  if (ascii(bytes, 4, 4) === 'ftyp') {
    const brand = ascii(bytes, 8, 4);
    if (brand === 'avif') return 'avif';
    if (HEIF_BRANDS.has(brand)) return 'heic';
  }
  return null;
}

export interface Picture {
  file: Blob;
  kind: PictureKind;
}

/** What the person is told for a file that can't be an avatar: the account's own rules. */
export function unusablePicture(): ApiError {
  return apiError('avatar_invalid', 'the picture cannot be used');
}

/** Checks a file before it is shown: its size, then what its bytes say it is. */
export async function readPicture(file: Blob, maxBytes = MAX_PICTURE_BYTES): Promise<Picture> {
  if (file.size === 0 || file.size > maxBytes) throw unusablePicture();
  const head = new Uint8Array(await file.slice(0, 16).arrayBuffer());
  const kind = pictureKindOf(head);
  if (!kind) throw unusablePicture();
  return { file, kind };
}

export function base64Of(bytes: Uint8Array): string {
  let text = '';
  const chunk = 0x8000;
  for (let index = 0; index < bytes.length; index += chunk) {
    text += String.fromCharCode(...bytes.subarray(index, index + chunk));
  }
  return btoa(text);
}

/** Draws the chosen square of a decoded picture into a PNG, at most `RASTER_SIDE` wide. */
export async function squareAsPng(image: CanvasImageSource, rect: CropRect): Promise<Uint8Array> {
  const side = Math.max(1, Math.min(RASTER_SIDE, Math.round(rect.size)));
  const canvas = document.createElement('canvas');
  canvas.width = side;
  canvas.height = side;
  const context = canvas.getContext('2d');
  if (!context) throw unusablePicture();
  context.imageSmoothingQuality = 'high';
  context.drawImage(image, rect.sx, rect.sy, rect.size, rect.size, 0, 0, side, side);
  const png = await new Promise<Blob>((resolve, reject) =>
    canvas.toBlob((blob) => (blob ? resolve(blob) : reject(unusablePicture())), 'image/png'),
  );
  return new Uint8Array(await png.arrayBuffer());
}
