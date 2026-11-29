// A greedy LZ4 block compressor for the harness and the tests; Linux compresses with lz4_flex.

const HASH_BITS = 16;
/** A match may not start in the last 12 bytes, and the last 5 are always literals. */
const MATCH_FIND_LIMIT = 12;
const LAST_LITERALS = 5;
const MAX_OFFSET = 65_535;

/** The block as lz4_flex's `compress_prepend_size` writes it. */
export function compressSizePrepended(input: Uint8Array): Uint8Array {
  const size = input.length;
  const output = new Uint8Array(4 + size + Math.ceil(size / 255) + 16);
  output[0] = size & 0xff;
  output[1] = (size >>> 8) & 0xff;
  output[2] = (size >>> 16) & 0xff;
  output[3] = (size >>> 24) & 0xff;
  let op = 4;
  let anchor = 0;
  const table = new Int32Array(1 << HASH_BITS).fill(-1);
  const read32 = (at: number) =>
    ((input[at] as number) |
      ((input[at + 1] as number) << 8) |
      ((input[at + 2] as number) << 16) |
      ((input[at + 3] as number) << 24)) >>>
    0;

  const writeLength = (rest: number) => {
    let left = rest;
    while (left >= 255) {
      output[op++] = 255;
      left -= 255;
    }
    output[op++] = left;
  };
  const writeSequence = (literalEnd: number, offset: number, matchLength: number) => {
    const literals = literalEnd - anchor;
    const tokenAt = op++;
    let token = Math.min(literals, 15) << 4;
    if (literals >= 15) writeLength(literals - 15);
    output.set(input.subarray(anchor, literalEnd), op);
    op += literals;
    if (matchLength > 0) {
      output[op++] = offset & 0xff;
      output[op++] = offset >>> 8;
      const extra = matchLength - 4;
      token |= Math.min(extra, 15);
      if (extra >= 15) writeLength(extra - 15);
    }
    output[tokenAt] = token;
  };

  let ip = 0;
  const matchEnd = size - LAST_LITERALS;
  while (ip < size - MATCH_FIND_LIMIT) {
    const sequence = read32(ip);
    const hash = Math.imul(sequence, 2_654_435_761) >>> (32 - HASH_BITS);
    const candidate = table[hash] as number;
    table[hash] = ip;
    if (candidate >= 0 && ip - candidate <= MAX_OFFSET && read32(candidate) === sequence) {
      let length = 4;
      while (ip + length < matchEnd && input[candidate + length] === input[ip + length]) length++;
      writeSequence(ip, ip - candidate, length);
      ip += length;
      anchor = ip;
      if (ip < size - MATCH_FIND_LIMIT) {
        const before = ip - 2;
        table[Math.imul(read32(before), 2_654_435_761) >>> (32 - HASH_BITS)] = before;
      }
    } else {
      ip++;
    }
  }
  writeSequence(size, 0, 0);
  return output.slice(0, op);
}
