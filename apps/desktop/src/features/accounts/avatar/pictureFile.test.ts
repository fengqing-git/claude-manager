import { describe, expect, it } from 'vitest';
import { base64Of, MAX_PICTURE_BYTES, pictureKindOf, readPicture } from './pictureFile';

const bytes = (...values: (number | string)[]) =>
  new Uint8Array(
    values.flatMap((value) =>
      typeof value === 'number' ? [value] : [...value].map((character) => character.charCodeAt(0)),
    ),
  );

/** A file of `size` bytes that starts with `head`, without allocating all of it. */
function sized(head: Uint8Array, size: number): Blob {
  const file = new Blob([head.slice()]);
  Object.defineProperty(file, 'size', { value: size });
  return file;
}

describe('an account picture file', () => {
  it('is known by its first bytes, whatever it is called', () => {
    expect(pictureKindOf(bytes(0x89, 'PNG', 0x0d, 0x0a, 0x1a, 0x0a))).toBe('png');
    expect(pictureKindOf(bytes(0xff, 0xd8, 0xff, 0xe0))).toBe('jpeg');
    expect(pictureKindOf(bytes('GIF89a'))).toBe('gif');
    expect(pictureKindOf(bytes('RIFF', 0, 0, 0, 0, 'WEBPVP8 '))).toBe('webp');
    expect(pictureKindOf(bytes(0, 0, 0, 24, 'ftypheic'))).toBe('heic');
    expect(pictureKindOf(bytes(0, 0, 0, 24, 'ftypmif1'))).toBe('heic');
    expect(pictureKindOf(bytes(0, 0, 0, 24, 'ftypavif'))).toBe('avif');
    expect(pictureKindOf(bytes(0, 0, 0, 24, 'ftypisom'))).toBeNull();
    expect(pictureKindOf(bytes('%PDF-1.7'))).toBeNull();
    expect(pictureKindOf(bytes())).toBeNull();
  });

  it('is refused before it is shown when it is empty, too large or not a picture', async () => {
    const png = bytes(0x89, 'PNG', 0x0d, 0x0a, 0x1a, 0x0a);
    await expect(readPicture(sized(png, 2048))).resolves.toMatchObject({ kind: 'png' });
    await expect(readPicture(sized(png, MAX_PICTURE_BYTES))).resolves.toMatchObject({
      kind: 'png',
    });
    const refused = { code: 'avatar_invalid' };
    await expect(readPicture(sized(png, MAX_PICTURE_BYTES + 1))).rejects.toMatchObject(refused);
    await expect(readPicture(new Blob([]))).rejects.toMatchObject(refused);
    await expect(readPicture(new Blob(['hello, world']))).rejects.toMatchObject(refused);
  });

  it('is sent as base64, in chunks the call stack can take', () => {
    expect(base64Of(bytes('hello'))).toBe('aGVsbG8=');
    const large = new Uint8Array(100_000).fill(0x41);
    expect(atob(base64Of(large))).toBe('A'.repeat(100_000));
  });
});
