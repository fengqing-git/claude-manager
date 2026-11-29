import { describe, expect, it } from 'vitest';
import { imageExtension, sanitizeForPaste } from './composerFiles';

describe('sanitizeForPaste', () => {
  it('keeps text and line breaks', () => {
    expect(sanitizeForPaste('第一行\n第二行\ttab')).toBe('第一行\n第二行\ttab');
  });

  it('removes what could end the paste or act as a key', () => {
    expect(sanitizeForPaste('a\u001b[201~b\u0003c\rd')).toBe('a[201~bcd');
  });
});

describe('imageExtension', () => {
  it('takes the formats the model reads and nothing else', () => {
    expect(imageExtension('image/png')).toBe('png');
    expect(imageExtension('image/jpeg')).toBe('jpg');
    expect(imageExtension('image/svg+xml')).toBeNull();
    expect(imageExtension('text/html')).toBeNull();
  });
});
