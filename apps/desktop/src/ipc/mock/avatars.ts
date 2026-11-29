// Account pictures, as the background service keeps them: the chosen square of the file it was
// given, as a 512-pixel PNG. A browser can draw that; where nothing can (tests), the file is kept
// as it came, which still shows.
import { MAX_PICTURE_BYTES, pictureKindOf } from '@/features/accounts/avatar/pictureFile';
import type { Methods } from '../methods';
import type { AvatarCrop } from '../types';
import type { MockRuntime } from './runtime';
import { pictureVersion } from './samplePictures';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

const AVATAR_SIZE = 512;
/** What a crop may overshoot the picture by, for rounding on the way. */
const SLACK = 1;
const READS = { png: 'image/png', jpeg: 'image/jpeg', webp: 'image/webp', gif: 'image/gif' };

function decode(runtime: MockRuntime, base64: string): Uint8Array {
  try {
    return Uint8Array.from(atob(base64), (character) => character.charCodeAt(0));
  } catch {
    return runtime.fail('avatar_invalid', 'the picture is not base64');
  }
}

function checkCrop(runtime: MockRuntime, crop: AvatarCrop, width: number, height: number) {
  const fits =
    crop.size > 0 &&
    crop.x >= -SLACK &&
    crop.y >= -SLACK &&
    crop.x + crop.size <= width + SLACK &&
    crop.y + crop.size <= height + SLACK;
  if (!fits) runtime.fail('invalid_request', 'the crop is outside the picture', { field: 'crop' });
}

/** The chosen square at 512 pixels, as a PNG `data:` URL. */
async function square(
  runtime: MockRuntime,
  bytes: Uint8Array,
  mime: string,
  base64: string,
  crop: AvatarCrop | undefined,
): Promise<string> {
  const original = `data:${mime};base64,${base64}`;
  if (typeof createImageBitmap !== 'function' || typeof document === 'undefined') return original;
  let bitmap: ImageBitmap;
  try {
    bitmap = await createImageBitmap(new Blob([bytes.slice()], { type: mime }));
  } catch {
    return runtime.fail('avatar_invalid', 'the picture could not be decoded');
  }
  try {
    const { width, height } = bitmap;
    const side = Math.min(width, height);
    const chosen = crop ?? { x: (width - side) / 2, y: (height - side) / 2, size: side };
    checkCrop(runtime, chosen, width, height);
    const canvas = document.createElement('canvas');
    canvas.width = AVATAR_SIZE;
    canvas.height = AVATAR_SIZE;
    const context = canvas.getContext('2d');
    if (!context) return original;
    context.imageSmoothingQuality = 'high';
    context.drawImage(
      bitmap,
      chosen.x,
      chosen.y,
      chosen.size,
      chosen.size,
      0,
      0,
      AVATAR_SIZE,
      AVATAR_SIZE,
    );
    return canvas.toDataURL('image/png');
  } finally {
    bitmap.close();
  }
}

export function avatarHandlers(runtime: MockRuntime) {
  const setAvatar: Handler<'instance.setAvatar'> = async ({ instance, image, crop }) => {
    const entry = runtime.findInstance(instance);
    const bytes = decode(runtime, image);
    if (bytes.length === 0 || bytes.length > MAX_PICTURE_BYTES) {
      runtime.fail('avatar_invalid', 'the picture is empty or too large');
    }
    const kind = pictureKindOf(bytes);
    if (kind === null || !(kind in READS)) {
      runtime.fail('avatar_invalid', 'the picture is not a PNG, JPEG, WebP or GIF file');
    }
    const mime = READS[kind as keyof typeof READS];
    const dataUrl = await square(runtime, bytes, mime, image, crop);
    const version = pictureVersion(dataUrl);
    runtime.state.avatars.set(entry.instance.id, { version, dataUrl });
    entry.instance = { ...entry.instance, avatar: version, updatedAt: runtime.timestamp() };
    runtime.instanceChanged(entry);
    return runtime.view(entry);
  };

  const clearAvatar: Handler<'instance.clearAvatar'> = ({ instance }) => {
    const entry = runtime.findInstance(instance);
    if (entry.instance.avatar === null) return runtime.view(entry);
    runtime.state.avatars.delete(entry.instance.id);
    entry.instance = { ...entry.instance, avatar: null, updatedAt: runtime.timestamp() };
    runtime.instanceChanged(entry);
    return runtime.view(entry);
  };

  const avatar: Handler<'instance.avatar'> = ({ instance }) => {
    const entry = runtime.findInstance(instance);
    const picture = runtime.state.avatars.get(entry.instance.id);
    return picture ? { ...picture } : null;
  };

  return {
    'instance.setAvatar': setAvatar,
    'instance.clearAvatar': clearAvatar,
    'instance.avatar': avatar,
  };
}
