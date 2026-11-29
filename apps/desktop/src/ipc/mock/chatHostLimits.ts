import type { ChatHostImage, ChatHostImageAdded } from '../types';

/** The daemon's limits on chat hosts (docs/protocol.md 〈保管中的對話分頁〉). */
export const MAX_CHAT_HOSTS = 32;
const MAX_RECORD_BYTES = 256 * 1024;
const MAX_RECORD_DEPTH = 32;
const MAX_IMAGE_BYTES = 8 * 1024 * 1024;
const MAX_HOST_IMAGES = 32;
const MAX_HOST_IMAGE_BYTES = 64 * 1024 * 1024;
const MAX_ALL_IMAGE_BYTES = 256 * 1024 * 1024;

function depthOf(value: unknown): number {
  if (typeof value !== 'object' || value === null) return 0;
  const children = Array.isArray(value) ? value : Object.values(value);
  return 1 + children.reduce<number>((deepest, child) => Math.max(deepest, depthOf(child)), 0);
}

/** Why the daemon would refuse a record; null when it takes it. */
export function checkRecord(record: unknown): string | null {
  if (typeof record !== 'object' || record === null || Array.isArray(record)) {
    return 'a record is a JSON object';
  }
  if (new TextEncoder().encode(JSON.stringify(record)).byteLength > MAX_RECORD_BYTES) {
    return 'the record is too large';
  }
  return depthOf(record) > MAX_RECORD_DEPTH ? 'the record is nested too deep' : null;
}

function decoded(data: string): Uint8Array | null {
  try {
    return Uint8Array.from(atob(data), (character) => character.charCodeAt(0));
  } catch {
    return null;
  }
}

/** The picture's type by its header: PNG, JPEG, GIF or WebP; null for anything else. */
export function imageType(data: string): string | null {
  const bytes = decoded(data.slice(0, 64));
  if (!bytes) return null;
  const starts = (...head: number[]) => head.every((byte, at) => bytes[at] === byte);
  if (starts(0x89, 0x50, 0x4e, 0x47)) return 'image/png';
  if (starts(0xff, 0xd8, 0xff)) return 'image/jpeg';
  if (starts(0x47, 0x49, 0x46, 0x38)) return 'image/gif';
  const webp = [0x57, 0x45, 0x42, 0x50].every((byte, at) => bytes[at + 8] === byte);
  return starts(0x52, 0x49, 0x46, 0x46) && webp ? 'image/webp' : null;
}

/** One host's pictures, as they were put. */
export class MockImages {
  bytes = 0;
  private readonly kept = new Map<string, { mediaType: string; data: string; bytes: number }>();

  /** Keeps a picture within the limits, `total` being every host's together; null past them. */
  put(data: string, mediaType: string, total: number): ChatHostImageAdded | null {
    const size = decoded(data)?.byteLength ?? Number.POSITIVE_INFINITY;
    const isOver =
      size > MAX_IMAGE_BYTES ||
      this.kept.size >= MAX_HOST_IMAGES ||
      this.bytes + size > MAX_HOST_IMAGE_BYTES ||
      total + size > MAX_ALL_IMAGE_BYTES;
    if (isOver) return null;
    const id = crypto.randomUUID();
    this.kept.set(id, { mediaType, data, bytes: size });
    this.bytes += size;
    return { id, mediaType };
  }

  get(id: string): ChatHostImage | null {
    const image = this.kept.get(id);
    return image ? { id, mediaType: image.mediaType, data: image.data } : null;
  }

  drop(id: string): void {
    const image = this.kept.get(id);
    if (!image) return;
    this.kept.delete(id);
    this.bytes -= image.bytes;
  }
}
