// The app's wallpaper, as the background service keeps it: the picture it was sent in chunks,
// re-encoded as a JPEG no larger than 5120 pixels along its longest edge. A browser can draw
// that; where nothing can (tests), the file is kept as it came, which still shows.
import { base64Of, pictureKindOf } from '@/features/accounts/avatar/pictureFile';
import { MAX_WALLPAPER_BYTES, WALLPAPER_CHUNK_BYTES } from '@/features/wallpaper/wallpaperFile';
import type { Methods } from '../methods';
import type { Preferences } from '../types';
import type { MockRuntime } from './runtime';
import { pictureVersion } from './samplePictures';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

/** `WALLPAPER_MAX_EDGE` in cm-proto. */
const MAX_EDGE = 5120;
const READS = { png: 'image/png', jpeg: 'image/jpeg', webp: 'image/webp', gif: 'image/gif' };
/** A few uploads at once, as the background service keeps them. */
const MAX_UPLOADS = 2;

export interface MockWallpaper {
  version: string;
  dataUrl: string;
  width: number;
  height: number;
}

function decode(runtime: MockRuntime, base64: string): Uint8Array {
  try {
    return Uint8Array.from(atob(base64), (character) => character.charCodeAt(0));
  } catch {
    return runtime.fail('avatar_invalid', 'the picture is not base64', { field: 'image' });
  }
}

/** The picture as a JPEG `data:` URL, scaled to fit `maxEdge`; as given where nothing draws. */
async function reencode(
  runtime: MockRuntime,
  bytes: Uint8Array,
  mime: string,
  maxEdge: number,
): Promise<Omit<MockWallpaper, 'version'>> {
  const original = { dataUrl: `data:${mime};base64,${base64Of(bytes)}`, width: 1, height: 1 };
  if (typeof createImageBitmap !== 'function' || typeof document === 'undefined') return original;
  let bitmap: ImageBitmap;
  try {
    bitmap = await createImageBitmap(new Blob([bytes.slice()], { type: mime }));
  } catch {
    return runtime.fail('avatar_invalid', 'the picture could not be decoded', { field: 'image' });
  }
  try {
    const scale = Math.min(1, maxEdge / Math.max(bitmap.width, bitmap.height));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(bitmap.width * scale));
    canvas.height = Math.max(1, Math.round(bitmap.height * scale));
    const context = canvas.getContext('2d');
    if (!context) return { ...original, width: bitmap.width, height: bitmap.height };
    context.fillStyle = '#000000';
    context.fillRect(0, 0, canvas.width, canvas.height);
    context.imageSmoothingQuality = 'high';
    context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    return {
      dataUrl: canvas.toDataURL('image/jpeg', 0.9),
      width: canvas.width,
      height: canvas.height,
    };
  } finally {
    bitmap.close();
  }
}

export function wallpaperHandlers(runtime: MockRuntime) {
  const { state } = runtime;
  const changed = (version: string | null): Preferences => {
    state.preferences = {
      ...state.preferences,
      wallpaper: { ...state.preferences.wallpaper, version },
    };
    runtime.emit({ event: 'prefs.changed', data: structuredClone(state.preferences) });
    return structuredClone(state.preferences);
  };

  const uploads = new Map<string, { size: number; chunks: Uint8Array[]; received: number }>();
  let nextUpload = 1;

  const beginUpload: Handler<'wallpaper.beginUpload'> = ({ size }) => {
    if (!Number.isInteger(size) || size <= 0 || size > MAX_WALLPAPER_BYTES) {
      runtime.fail('avatar_invalid', 'the picture is empty or larger than 50 MB', {
        field: 'image',
      });
    }
    const upload = `upload-${nextUpload++}`;
    uploads.set(upload, { size, chunks: [], received: 0 });
    while (uploads.size > MAX_UPLOADS) uploads.delete(uploads.keys().next().value as string);
    return { upload };
  };

  const uploadChunk: Handler<'wallpaper.uploadChunk'> = ({ upload, offset, data }) => {
    const entry = uploads.get(upload) ?? runtime.fail('not_found', `upload ${upload}`);
    const bytes = decode(runtime, data);
    if (bytes.length === 0 || bytes.length > WALLPAPER_CHUNK_BYTES) {
      runtime.fail('invalid_request', 'a chunk holds 1 byte to 4 MiB', { field: 'data' });
    }
    if (offset !== entry.received || entry.received + bytes.length > entry.size) {
      runtime.fail('invalid_request', 'chunks must come in order', { field: 'offset' });
    }
    entry.chunks.push(bytes);
    entry.received += bytes.length;
    return null;
  };

  const set: Handler<'wallpaper.set'> = async ({ upload }) => {
    const entry = uploads.get(upload) ?? runtime.fail('not_found', `upload ${upload}`);
    uploads.delete(upload);
    if (entry.received !== entry.size) {
      runtime.fail('invalid_request', 'the picture was not sent whole', { field: 'offset' });
    }
    const bytes = new Uint8Array(entry.size);
    let at = 0;
    for (const chunk of entry.chunks) {
      bytes.set(chunk, at);
      at += chunk.length;
    }
    const kind = pictureKindOf(bytes);
    if (kind === null || !(kind in READS)) {
      runtime.fail('avatar_invalid', 'not a PNG, JPEG, WebP or GIF picture', { field: 'image' });
    }
    const picture = await reencode(runtime, bytes, READS[kind as keyof typeof READS], MAX_EDGE);
    const version = pictureVersion(picture.dataUrl);
    state.wallpaper = { ...picture, version };
    return changed(version);
  };

  const clear: Handler<'wallpaper.clear'> = () => {
    state.wallpaper = null;
    return changed(null);
  };

  const get: Handler<'wallpaper.get'> = ({ maxEdge }) => {
    if (maxEdge !== undefined && maxEdge !== null && (maxEdge < 256 || maxEdge > 16_384)) {
      runtime.fail('invalid_request', 'maxEdge must be 256 to 16384', { field: 'maxEdge' });
    }
    const picture = state.preferences.wallpaper.version ? state.wallpaper : null;
    return picture ? { ...picture } : null;
  };

  return {
    'wallpaper.beginUpload': beginUpload,
    'wallpaper.uploadChunk': uploadChunk,
    'wallpaper.set': set,
    'wallpaper.clear': clear,
    'wallpaper.get': get,
  };
}
