/** Formats the background service reads as they are; anything else is drawn into a PNG first. */
const READABLE = new Set(['image/png', 'image/jpeg']);

/** Whether a dropped or pasted file looks like a picture worth trying. */
export function isImageFile(file: { type: string; name: string }): boolean {
  return (
    file.type.startsWith('image/') || /\.(png|jpe?g|heic|heif|webp|gif|tiff?|bmp)$/i.test(file.name)
  );
}

function base64(bytes: Uint8Array): string {
  let text = '';
  const chunk = 0x8000;
  for (let index = 0; index < bytes.length; index += chunk) {
    text += String.fromCharCode(...bytes.subarray(index, index + chunk));
  }
  return btoa(text);
}

/** Draws a picture the web view can decode (HEIC, WebP, GIF…) into a PNG. */
async function asPng(blob: Blob): Promise<Uint8Array> {
  const bitmap = await createImageBitmap(blob);
  try {
    const canvas = document.createElement('canvas');
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    const context = canvas.getContext('2d');
    if (!context) throw new Error('no 2d context');
    context.drawImage(bitmap, 0, 0);
    const png = await new Promise<Blob>((resolve, reject) =>
      canvas.toBlob(
        (result) => (result ? resolve(result) : reject(new Error('no PNG'))),
        'image/png',
      ),
    );
    return new Uint8Array(await png.arrayBuffer());
  } finally {
    bitmap.close();
  }
}

/** A picture's bytes as base64 the background service accepts (PNG or JPEG). */
export async function encodeImage(blob: Blob): Promise<string> {
  const bytes = READABLE.has(blob.type)
    ? new Uint8Array(await blob.arrayBuffer())
    : await asPng(blob);
  return base64(bytes);
}
