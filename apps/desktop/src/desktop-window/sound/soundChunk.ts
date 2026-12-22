/** Sound is 48 kHz, stereo, interleaved signed 16-bit little-endian samples, as Linux mixes it. */
export const SOUND_RATE = 48_000;

const FRAME_BYTES = 4;
/** The position before the samples. */
const HEADER_BYTES = 8;
/** As `cm-desktop-wire` allows one message to carry: 100 ms. */
const MAX_SOUND_BYTES = 19_200;
/** The high half of the largest whole number JavaScript counts exactly. */
const MAX_HIGH = 2 ** 21;

export interface SoundChunk {
  /** The first frame's number on Linux's clock, which runs on through silence. */
  position: number;
  /** Left and right in turn. */
  samples: Int16Array;
}

/** Reads `[u64 LE position][samples]`; null when it is anything else. */
export function readSound(message: unknown): SoundChunk | null {
  if (Object.prototype.toString.call(message) !== '[object ArrayBuffer]') return null;
  const buffer = message as ArrayBuffer;
  const bytes = buffer.byteLength - HEADER_BYTES;
  if (bytes < FRAME_BYTES || bytes > MAX_SOUND_BYTES || bytes % FRAME_BYTES !== 0) return null;
  const header = new DataView(buffer);
  const high = header.getUint32(4, true);
  if (high >= MAX_HIGH) return null;
  return {
    position: high * 2 ** 32 + header.getUint32(0, true),
    samples: new Int16Array(buffer, HEADER_BYTES),
  };
}

/** Where the sound after `chunk` starts. */
export function soundEnd({ position, samples }: SoundChunk): number {
  return position + samples.length / 2;
}
