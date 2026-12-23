// The clipboard takes a PNG: one goes as it is, a picture of any other kind is drawn into one.
import { sniffImageType } from '../composerFiles';

/** What the shell puts on the clipboard at most (`ImageLimits::DESKTOP`). */
const MAX_SIDE_PX = 16_384;
const MAX_PIXELS = 40_000_000;

/** The picture as a PNG; null when it is too large for the clipboard to be worth drawing. */
export async function pngBytes(picture: Blob): Promise<Uint8Array | null> {
  const bytes = new Uint8Array(await picture.arrayBuffer());
  if (sniffImageType(bytes) === 'image/png') return bytes;
  const bitmap = await createImageBitmap(picture);
  try {
    const { width, height } = bitmap;
    if (Math.max(width, height) > MAX_SIDE_PX || width * height > MAX_PIXELS) return null;
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext('2d');
    if (!context) throw new Error('no 2d context');
    context.drawImage(bitmap, 0, 0);
    const png = await new Promise<Blob>((resolve, reject) =>
      canvas.toBlob((drawn) => (drawn ? resolve(drawn) : reject(new Error('no PNG'))), 'image/png'),
    );
    return new Uint8Array(await png.arrayBuffer());
  } finally {
    bitmap.close();
  }
}
