import {
  base64Of,
  type Picture,
  SERVICE_READS,
  unusablePicture,
} from '@/features/accounts/avatar/pictureFile';
import type { DaemonClient } from '@/ipc/client';

/** `WALLPAPER_MAX_EDGE` in cm-proto: the background service keeps nothing larger. */
export const WALLPAPER_MAX_EDGE = 5120;
/**
 * `MAX_WALLPAPER_INPUT_BYTES` in cm-proto: 4K and 8K pictures saved as PNG are often tens of
 * megabytes, far more than an avatar may be.
 */
export const MAX_WALLPAPER_BYTES = 50 * 1024 * 1024;
/** `WALLPAPER_CHUNK_BYTES` in cm-proto: one request carries at most this much of a picture. */
export const WALLPAPER_CHUNK_BYTES = 4 * 1024 * 1024;

/** Draws a picture only the web view decodes (HEIC, AVIF) into a JPEG the service reads. */
async function asJpeg(file: Blob): Promise<Uint8Array> {
  const url = URL.createObjectURL(file);
  try {
    const image = new Image();
    image.src = url;
    await image.decode().catch(() => {
      throw unusablePicture();
    });
    const { naturalWidth: width, naturalHeight: height } = image;
    if (width === 0 || height === 0) throw unusablePicture();
    const scale = Math.min(1, WALLPAPER_MAX_EDGE / Math.max(width, height));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(width * scale));
    canvas.height = Math.max(1, Math.round(height * scale));
    const context = canvas.getContext('2d');
    if (!context) throw unusablePicture();
    context.imageSmoothingQuality = 'high';
    context.drawImage(image, 0, 0, canvas.width, canvas.height);
    const jpeg = await new Promise<Blob>((resolve, reject) =>
      canvas.toBlob(
        (blob) => (blob ? resolve(blob) : reject(unusablePicture())),
        'image/jpeg',
        0.92,
      ),
    );
    if (jpeg.size > MAX_WALLPAPER_BYTES) throw unusablePicture();
    return new Uint8Array(await jpeg.arrayBuffer());
  } finally {
    URL.revokeObjectURL(url);
  }
}

/**
 * The bytes `wallpaper.set` gets for a picture: the file as it is when the background service
 * reads its format, so it decodes and scales from the original; a JPEG drawn here otherwise.
 */
export async function wallpaperBytes(picture: Picture): Promise<Uint8Array> {
  if (SERVICE_READS.has(picture.kind)) return new Uint8Array(await picture.file.arrayBuffer());
  return asJpeg(picture.file);
}

/**
 * Sends a picture to the background service chunk by chunk, as one request may not carry it
 * whole, and names the upload `wallpaper.set` keeps.
 */
export async function uploadWallpaper(client: DaemonClient, bytes: Uint8Array): Promise<string> {
  const { upload } = await client.call('wallpaper.beginUpload', { size: bytes.length });
  for (let offset = 0; offset < bytes.length; offset += WALLPAPER_CHUNK_BYTES) {
    const data = base64Of(bytes.subarray(offset, offset + WALLPAPER_CHUNK_BYTES));
    await client.call('wallpaper.uploadChunk', { upload, offset, data });
  }
  return upload;
}
