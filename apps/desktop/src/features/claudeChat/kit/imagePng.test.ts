import { afterEach, describe, expect, it, vi } from 'vitest';
import { pngBytes } from './imagePng';

const PNG = Uint8Array.from([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10, 1, 2, 3]);
const JPEG = Uint8Array.from([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3]);

/** Decodes any picture to one of this size, and draws every canvas into `PNG`. */
function pictures(width: number, height: number) {
  const bitmap = { width, height, close: vi.fn() };
  const drawImage = vi.fn();
  vi.stubGlobal(
    'createImageBitmap',
    vi.fn(async () => bitmap),
  );
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({
    drawImage,
  } as unknown as CanvasRenderingContext2D);
  vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation(function (
    this: HTMLCanvasElement,
    done,
    type,
  ) {
    expect([this.width, this.height, type]).toEqual([width, height, 'image/png']);
    done(new Blob([PNG]));
  });
  return { bitmap, drawImage };
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('a picture as the PNG a clipboard takes', () => {
  it('leaves a PNG as it is, whatever the file is called', async () => {
    const { drawImage } = pictures(1, 1);
    expect(await pngBytes(new Blob([PNG], { type: 'image/jpeg' }))).toEqual(PNG);
    expect(drawImage).not.toHaveBeenCalled();
  });

  it('draws any other kind at its own size', async () => {
    const { bitmap, drawImage } = pictures(4032, 3024);
    expect(await pngBytes(new Blob([JPEG]))).toEqual(PNG);
    expect(drawImage).toHaveBeenCalledWith(bitmap, 0, 0);
    expect(bitmap.close).toHaveBeenCalled();
  });

  it.each([
    [8064, 6048],
    [16_385, 10],
  ])('draws nothing for one of %i × %i, which the clipboard would refuse', async (...size) => {
    const { bitmap, drawImage } = pictures(...size);
    expect(await pngBytes(new Blob([JPEG]))).toBeNull();
    expect(drawImage).not.toHaveBeenCalled();
    expect(bitmap.close).toHaveBeenCalled();
  });
});
