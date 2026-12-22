// Images on screen live as blob URLs. The page's security policy doesn't let it read one back, so
// the bytes stay here for when the person wants to save the image.

const blobs = new Map<string, Blob>();

export function imageUrl(blob: Blob): string {
  const url = URL.createObjectURL(blob);
  blobs.set(url, blob);
  return url;
}

export function releaseImage(url: string): void {
  URL.revokeObjectURL(url);
  blobs.delete(url);
}

const DATA_URL = /^data:(image\/[a-z0-9.+-]+);base64,/;

/** A small image of a saved conversation comes whole inside its address. */
function dataBlob(url: string): Blob | null {
  const head = DATA_URL.exec(url);
  if (!head?.[1]) return null;
  try {
    const bytes = Uint8Array.from(atob(url.slice(head[0].length)), (byte) => byte.charCodeAt(0));
    return new Blob([bytes], { type: head[1] });
  } catch {
    return null;
  }
}

export function imageBlob(url: string): Blob | null {
  return blobs.get(url) ?? dataBlob(url);
}

const EXTENSIONS: Readonly<Record<string, string>> = {
  'image/png': 'png',
  'image/jpeg': 'jpg',
  'image/gif': 'gif',
  'image/webp': 'webp',
};

/** `image-20261104-093015.png`, in local time. Plain enough for the native save dialog. */
export function imageFileName(type: string, now: Date): string {
  const two = (value: number) => String(value).padStart(2, '0');
  const day = `${now.getFullYear()}${two(now.getMonth() + 1)}${two(now.getDate())}`;
  const time = `${two(now.getHours())}${two(now.getMinutes())}${two(now.getSeconds())}`;
  return `image-${day}-${time}.${EXTENSIONS[type] ?? 'png'}`;
}
