import { describe, expect, it } from 'vitest';
import { imageBlob } from './imageBlobs';

/** The blob as a `data:` address again, which holds its type and every byte. */
function addressOf(blob: Blob): Promise<unknown> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

describe('imageBlob', () => {
  it('reads a small image of an old chat out of its data address', async () => {
    const url = `data:image/png;base64,${btoa('\x89PNG\r\n\x1a\n\x00\xff')}`;
    const blob = imageBlob(url);
    expect(blob?.type).toBe('image/png');
    expect(blob && (await addressOf(blob))).toBe(url);
  });

  it('has nothing for an address it cannot read or never made', () => {
    expect(imageBlob('blob:somewhere-else')).toBeNull();
    expect(imageBlob('data:text/html;base64,PGI+')).toBeNull();
    expect(imageBlob('data:image/png;base64,%%%')).toBeNull();
  });
});
