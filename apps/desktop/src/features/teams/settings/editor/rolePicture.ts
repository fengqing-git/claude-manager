// A picture for a role (docs/role-teams.md〈安全〉): PNG, JPEG, WebP or GIF up to 10 MB, read from
// its first bytes; the daemon decodes it again and draws a fresh 512 px PNG. HEIC and AVIF only a
// web view decodes, so they go as a PNG of the square picked.
import {
  base64Of,
  MAX_PICTURE_BYTES,
  PICTURE_ACCEPT,
  type Picture,
  pictureKindOf,
  SERVICE_READS,
  squareAsPng,
} from '@/features/accounts/avatar/pictureFile';
import type { CropRect } from '@/features/avatarCrop/avatarCrop';
import type { SetTeamRoleImage } from '@/ipc/types';

export const PICTURE_TYPES = PICTURE_ACCEPT;

/** Why a picture can't be a role's, as the person is told. */
export type PictureProblem =
  | 'empty'
  | 'tooLarge'
  | 'unsupported'
  | 'unreadable'
  | 'undecodable'
  | 'required'
  | 'refused';

export async function readRolePicture(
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

/** The square as a PNG `data:` address, for the preview. */
export async function previewOf(image: CanvasImageSource, rect: CropRect): Promise<string> {
  const png = await squareAsPng(image, rect);
  return `data:image/png;base64,${base64Of(png)}`;
}

/** `teams.setRoleImage` for the square picked: the file as it was read, or a PNG of the square. */
export async function roleImageCall(
  team: string,
  role: string,
  picture: Picture,
  rect: CropRect,
  preview: string,
): Promise<SetTeamRoleImage> {
  if (SERVICE_READS.has(picture.kind)) {
    const bytes = new Uint8Array(await picture.file.arrayBuffer());
    return {
      team,
      role,
      image: base64Of(bytes),
      crop: { x: rect.sx, y: rect.sy, size: rect.size },
    };
  }
  return { team, role, image: preview.slice(preview.indexOf(',') + 1) };
}
