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

/** The text a person could type: no control characters, so it can't leave the bracketed paste. */
export function sanitizeForPaste(text: string): string {
  // biome-ignore lint/suspicious/noControlCharactersInRegex: control characters are the target.
  return text.replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/g, '');
}
