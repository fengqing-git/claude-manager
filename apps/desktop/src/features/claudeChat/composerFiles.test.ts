import { describe, expect, it } from 'vitest';
import { imageExtension } from './composerFiles';

describe('imageExtension', () => {
  it('takes the formats the model reads and nothing else', () => {
    expect(imageExtension('image/png')).toBe('png');
    expect(imageExtension('image/jpeg')).toBe('jpg');
    expect(imageExtension('image/svg+xml')).toBeNull();
    expect(imageExtension('text/html')).toBeNull();
  });
});
