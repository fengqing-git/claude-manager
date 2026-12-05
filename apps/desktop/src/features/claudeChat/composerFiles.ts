export const MAX_IMAGE_BYTES = 8 * 1024 * 1024;
export const MAX_IMAGES = 5;
/** The largest file a message takes (`chat.addFile`), and how many it takes. */
export const MAX_FILE_BYTES = 30 * 1024 * 1024;
export const MAX_FILES = 10;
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

/** A file on its way into the box: what it was called where it came from, and its bytes. */
export interface NamedFile {
  name: string;
  file: Blob;
}

/** A file in the box. The message names its path once it is written into the account's Linux. */
export interface PendingFile extends NamedFile {
  id: string;
}

export function imageExtension(type: string): string | null {
  return EXTENSIONS[type] ?? null;
}

/** The most bytes the box takes of this file: fewer of a photo. */
export function byteLimit(file: Blob): number {
  return imageExtension(file.type) === null ? MAX_FILE_BYTES : MAX_IMAGE_BYTES;
}

/** The photo type a file's first bytes show, for one nothing said the type of; null if none. */
export function sniffImageType(head: Uint8Array): string | null {
  const text = String.fromCharCode(...head.subarray(0, 12));
  if (text.startsWith('\x89PNG')) return 'image/png';
  if (text.startsWith('\xff\xd8\xff')) return 'image/jpeg';
  if (text.startsWith('GIF8')) return 'image/gif';
  if (text.startsWith('RIFF') && text.slice(8, 12) === 'WEBP') return 'image/webp';
  return null;
}
