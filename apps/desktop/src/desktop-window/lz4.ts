/** A block that is not valid LZ4 or does not hold the pixels its rectangle needs. */
export class Lz4Error extends Error {
  override readonly name = 'Lz4Error';
}

/** Copies shorter than this go byte by byte: cheaper than a native call for each. */
const SHORT_COPY = 32;

/**
 * Decompresses one block as lz4_flex's `compress_prepend_size` writes it: a little-endian u32
 * of the uncompressed size, then the LZ4 block. The size must be `expected` exactly, and the
 * block must fill exactly that many bytes of `output` from its start, reading nothing past its
 * own end: anything else throws `Lz4Error` before a byte past `expected` is written.
 */
export function decompressSizePrepended(
  block: Uint8Array,
  expected: number,
  output: Uint8Array,
): void {
  if (block.length < 4) throw new Lz4Error('block shorter than its size prefix');
  const claimed =
    ((block[0] ?? 0) |
      ((block[1] ?? 0) << 8) |
      ((block[2] ?? 0) << 16) |
      ((block[3] ?? 0) << 24)) >>>
    0;
  if (claimed !== expected) throw new Lz4Error(`block claims ${claimed} bytes, not ${expected}`);
  if (output.length < expected) throw new RangeError('output buffer too small');
  decompressBlock(block, 4, output, expected);
}

function decompressBlock(input: Uint8Array, start: number, output: Uint8Array, end: number): void {
  const inputEnd = input.length;
  let ip = start;
  let op = 0;
  for (;;) {
    if (ip >= inputEnd) throw new Lz4Error('block ends before its last sequence');
    const token = input[ip++] as number;

    let literals = token >>> 4;
    if (literals === 15) {
      let byte: number;
      do {
        if (ip >= inputEnd) throw new Lz4Error('literal length runs past the block');
        byte = input[ip++] as number;
        literals += byte;
        if (literals > end - op) throw new Lz4Error('literals overflow the output');
      } while (byte === 255);
    }
    if (literals > inputEnd - ip) throw new Lz4Error('literals run past the block');
    if (literals > end - op) throw new Lz4Error('literals overflow the output');
    if (literals < SHORT_COPY) {
      for (const stop = ip + literals; ip < stop; ) output[op++] = input[ip++] as number;
    } else {
      output.set(input.subarray(ip, ip + literals), op);
      ip += literals;
      op += literals;
    }

    // The last sequence has literals only.
    if (ip === inputEnd) break;

    if (inputEnd - ip < 2) throw new Lz4Error('match offset runs past the block');
    const offset = (input[ip] as number) | ((input[ip + 1] as number) << 8);
    ip += 2;
    if (offset === 0 || offset > op) throw new Lz4Error('match offset outside the output');

    let length = (token & 15) + 4;
    if ((token & 15) === 15) {
      let byte: number;
      do {
        if (ip >= inputEnd) throw new Lz4Error('match length runs past the block');
        byte = input[ip++] as number;
        length += byte;
        if (length > end - op) throw new Lz4Error('match overflows the output');
      } while (byte === 255);
    }
    if (length > end - op) throw new Lz4Error('match overflows the output');
    copyMatch(output, op, offset, length);
    op += length;
  }
  if (op !== end) throw new Lz4Error(`block holds ${op} bytes, not ${end}`);
}

function copyMatch(output: Uint8Array, at: number, offset: number, length: number): void {
  const from = at - offset;
  if (length < SHORT_COPY) {
    for (let index = 0; index < length; index++) {
      output[at + index] = output[from + index] as number;
    }
  } else if (offset >= length) {
    output.copyWithin(at, from, from + length);
  } else {
    // An overlapping match repeats the last `offset` bytes; each pass doubles what is copied.
    let copied = 0;
    while (copied < length) {
      const chunk = Math.min(offset + copied, length - copied);
      output.copyWithin(at + copied, from, from + chunk);
      copied += chunk;
    }
  }
}
