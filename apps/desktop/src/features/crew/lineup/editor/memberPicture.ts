// A picture for a card: PNG, JPEG, WebP or GIF up to 10 MB, read from its first bytes; the daemon
// decodes it again and draws a fresh one. HEIC and AVIF only a web view decodes, so they go as a
// PNG of the square picked.
import {
  base64Of,
  MAX_PICTURE_BYTES,
  type Picture,
  pictureKindOf,
  SERVICE_READS,
  squareAsPng,
} from '@/features/accounts/avatar/pictureFile';
import type { CropRect } from '@/features/avatarCrop/avatarCrop';
import type { SetCrewMemberImage } from '@/ipc/types';

export type PictureProblem =
  | 'empty'
  | 'tooLarge'
  | 'unsupported'
  | 'unreadable'
  | 'undecodable'
  | 'refused';

export async function readMemberPicture(
  file: Blob,
): Promise<{ picture: Picture } | { problem: PictureProblem }> {
  if (file.size === 0) return { problem: 'empty' };
  if (file.size > MAX_PICTURE_BYTES) return { problem: 'tooLarge' };
  let head: Uint8Array;
  try {
    head = new Uint8Array(await file.slice(0, 16).arrayBuffer());
  } catch {
    return { problem: 'unreadable' };
  }
  const kind = pictureKindOf(head);
  return kind ? { picture: { file, kind } } : { problem: 'unsupported' };
}

/** The file as it was read with the square picked, or a PNG of that square. */
export async function imageParams(
  picture: Picture,
  image: CanvasImageSource,
  rect: CropRect,
): Promise<Pick<SetCrewMemberImage, 'data' | 'crop'>> {
  if (!SERVICE_READS.has(picture.kind)) {
    return { data: base64Of(await squareAsPng(image, rect)) };
  }
  return {
    data: base64Of(new Uint8Array(await picture.file.arrayBuffer())),
    crop: { x: rect.sx, y: rect.sy, size: rect.size },
  };
}
