import { imageExtension, MAX_IMAGE_BYTES } from '@/features/claudeChat/composerFiles';

/** The most a message to a task may say, in UTF-8 bytes (`MAX_CREW_MESSAGE_BYTES`). */
export const MAX_MESSAGE_BYTES = 16 * 1024;

const encoder = new TextEncoder();

export function utf8Length(text: string): number {
  return encoder.encode(text).length;
}

export interface ScreenedImages {
  accepted: Blob[];
  tooLarge: number;
  /** Files that are not PNG, JPEG, GIF or WebP. */
  unsupported: number;
}

/** Sorts what was pasted, picked or dropped into photos the daemon takes and the rest. */
export function screenImages(files: readonly Blob[]): ScreenedImages {
  const accepted: Blob[] = [];
  let tooLarge = 0;
  let unsupported = 0;
  for (const file of files) {
    if (imageExtension(file.type) === null) unsupported += 1;
    else if (file.size > MAX_IMAGE_BYTES) tooLarge += 1;
    else accepted.push(file);
  }
  return { accepted, tooLarge, unsupported };
}

/** `crew.addImage` takes the bytes as base64; one frame holds an 8 MiB photo encoded. */
export function toBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error);
    reader.onload = () => resolve(String(reader.result).replace(/^data:[^,]*,/, ''));
    reader.readAsDataURL(blob);
  });
}
