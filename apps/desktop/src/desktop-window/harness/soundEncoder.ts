/**
 * A piece of sound as the shell sends it: `[u64 LE position][s16le stereo]`; `samples` are left
 * and right in turn.
 */
export function encodeSound(position: number, samples: Int16Array): ArrayBuffer {
  const buffer = new ArrayBuffer(8 + samples.byteLength);
  new DataView(buffer).setBigUint64(0, BigInt(position), true);
  new Int16Array(buffer, 8).set(samples);
  return buffer;
}
