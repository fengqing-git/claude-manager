export const MAX_IMAGE_BYTES = 8 * 1024 * 1024;
export const MAX_IMAGES = 5;
/** The most a message may hold; the box takes no more. */
export const MAX_PROMPT_CHARS = 200_000;

const EXTENSIONS: Readonly<Record<string, string>> = {
  'image/png': 'png',
  'image/jpeg': 'jpg',
  'image/gif': 'gif',
  'image/webp': 'webp',
};

export interface PendingImage {
  id: string;
  ext: string;
  /** Object URL for the thumbnail. */
  preview: string;
  file: Blob;
}

export function imageExtension(type: string): string | null {
  return EXTENSIONS[type] ?? null;
}
