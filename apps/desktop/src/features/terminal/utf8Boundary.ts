/** The longest UTF-8 character. */
export const MAX_CHARACTER_BYTES = 4;

/**
 * How many bytes just before `end` begin a character whose remaining bytes lie beyond `end`.
 * Zero when `bytes` ends on a character boundary there, or in bytes that are not UTF-8.
 */
export function incompleteTailLength(bytes: Uint8Array, end: number): number {
  for (let back = 1; back < MAX_CHARACTER_BYTES && back <= end; back += 1) {
    const byte = bytes[end - back] ?? 0;
    const isContinuation = (byte & 0xc0) === 0x80;
    if (!isContinuation) return characterLength(byte) > back ? back : 0;
  }
  return 0;
}

function characterLength(lead: number): number {
  if (lead >= 0xf0 && lead <= 0xf7) return 4;
  if (lead >= 0xe0 && lead <= 0xef) return 3;
  if (lead >= 0xc0 && lead <= 0xdf) return 2;
  return 1;
}
