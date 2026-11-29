import { describe, expect, it } from 'vitest';
import { bytesOfDataUrl, measureTones } from './picture';
import { UNKNOWN_TONES } from './tones';

describe('bytesOfDataUrl', () => {
  it('reads the bytes of a base64 data URL', () => {
    expect([...bytesOfDataUrl('data:image/jpeg;base64,/9j/4A==')]).toEqual([
      0xff, 0xd8, 0xff, 0xe0,
    ]);
  });

  it('refuses anything else', () => {
    expect(() => bytesOfDataUrl('blob:tauri://localhost/1')).toThrow();
    expect(() => bytesOfDataUrl('data:image/svg+xml,<svg/>')).toThrow();
    expect(() => bytesOfDataUrl('https://example.com/a.jpg')).toThrow();
  });
});

describe('measureTones', () => {
  it('assumes the worst where nothing can draw the picture', () => {
    const image = { naturalWidth: 400, naturalHeight: 300 } as HTMLImageElement;
    expect(measureTones(image)).toBe(UNKNOWN_TONES);
  });
});
