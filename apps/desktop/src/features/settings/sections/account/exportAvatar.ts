import type { CropRect } from '@/features/avatarCrop/avatarCrop';

/** The server keeps 256 pixels; twice that leaves it room to re-encode without blur. */
export const AVATAR_SIZE = 512;

function toBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const url = String(reader.result);
      resolve(url.slice(url.indexOf(',') + 1));
    };
    reader.onerror = () => reject(reader.error ?? new Error('could not read the picture'));
    reader.readAsDataURL(blob);
  });
}

/**
 * Draws the chosen square of the picture at `AVATAR_SIZE` and encodes it for
 * `profile.setAvatar`: PNG for PNG pictures, which may be transparent, JPEG otherwise.
 */
export async function exportAvatar(
  image: CanvasImageSource,
  rect: CropRect,
  sourceType: string,
): Promise<{ image: string; mime: string }> {
  const canvas = document.createElement('canvas');
  canvas.width = AVATAR_SIZE;
  canvas.height = AVATAR_SIZE;
  const context = canvas.getContext('2d');
  if (!context) throw new Error('drawing the picture is not supported');
  const mime = sourceType === 'image/png' ? 'image/png' : 'image/jpeg';
  if (mime === 'image/jpeg') {
    context.fillStyle = '#ffffff';
    context.fillRect(0, 0, AVATAR_SIZE, AVATAR_SIZE);
  }
  context.imageSmoothingQuality = 'high';
  context.drawImage(image, rect.sx, rect.sy, rect.size, rect.size, 0, 0, AVATAR_SIZE, AVATAR_SIZE);
  const blob = await new Promise<Blob>((resolve, reject) =>
    canvas.toBlob(
      (result) => (result ? resolve(result) : reject(new Error('could not encode the picture'))),
      mime,
      0.9,
    ),
  );
  return { image: await toBase64(blob), mime };
}
