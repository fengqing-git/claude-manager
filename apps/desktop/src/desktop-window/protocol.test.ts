import { describe, expect, it } from 'vitest';
import { encodeFrame } from './harness/frameEncoder';
import {
  FrameError,
  MAX_TEXT_BYTES,
  parseAttached,
  parseControlMessage,
  parseFrame,
  sendableText,
  utf8Length,
} from './protocol';

/** `header` as an object, or as JSON text for what `JSON.stringify` cannot write. */
function frameBuffer(header: unknown, payload: Uint8Array = new Uint8Array(0)): ArrayBuffer {
  const text = typeof header === 'string' ? header : JSON.stringify(header);
  const json = new TextEncoder().encode(text);
  const bytes = new Uint8Array(4 + json.length + payload.length);
  new DataView(bytes.buffer).setUint32(0, json.length, true);
  bytes.set(json, 4);
  bytes.set(payload, 4 + json.length);
  return bytes.buffer;
}

const header = {
  id: 1,
  serial: 7,
  scale: 2,
  width: 100,
  height: 50,
  rects: [{ x: 0, y: 0, width: 10, height: 10, len: 8 }],
};

function refusal(buffer: ArrayBuffer): FrameError {
  try {
    parseFrame(buffer);
  } catch (error) {
    if (error instanceof FrameError) return error;
    throw error;
  }
  throw new Error('the frame was accepted');
}

describe('parseFrame', () => {
  it('splits a frame the shell sends into its header and blocks', () => {
    const pixels = new Uint8Array(4 * 4 * 4).fill(9);
    const buffer = encodeFrame({ id: 3, serial: 11, scale: 1, width: 8, height: 8 }, [
      { x: 4, y: 4, width: 4, height: 4, pixels },
    ]);
    const { header: parsed, payload } = parseFrame(buffer);
    expect(parsed).toMatchObject({ id: 3, serial: 11, scale: 1, width: 8, height: 8 });
    expect(parsed.rects).toHaveLength(1);
    expect(payload.length).toBe(parsed.rects[0]?.len);
  });

  it('refuses a buffer too short for its header length', () => {
    expect(refusal(new ArrayBuffer(2)).message).toMatch(/shorter/);
    const bytes = new Uint8Array(8);
    new DataView(bytes.buffer).setUint32(0, 100, true);
    expect(refusal(bytes.buffer).message).toMatch(/header length/);
  });

  it('refuses a header that is not JSON or not UTF-8', () => {
    const bytes = new Uint8Array([3, 0, 0, 0, 0xff, 0xfe, 0x7b]);
    expect(refusal(bytes.buffer).message).toMatch(/not JSON/);
    expect(refusal(frameBuffer([1, 2])).message).toMatch(/not an object/);
  });

  it('refuses a frame without a usable id or serial, so it cannot be acknowledged', () => {
    expect(refusal(frameBuffer({ ...header, id: -1 })).frame).toBeUndefined();
    expect(refusal(frameBuffer({ ...header, serial: 1.5 })).frame).toBeUndefined();
    expect(refusal(frameBuffer({ ...header, serial: 2 ** 60 })).frame).toBeUndefined();
  });

  // Windows scales between whole ones (125 %); Linux then renders at that scale exactly.
  it.each([1, 1.25, 1.5, 1.75, 140 / 120, 2, 4])('takes a frame at scale %s', (scale) => {
    const { header: parsed } = parseFrame(frameBuffer({ ...header, scale }, new Uint8Array(8)));
    expect(parsed.scale).toBe(scale);
  });

  it('refuses an infinite scale, which JSON can spell', () => {
    const json = JSON.stringify(header).replace('"scale":2', '"scale":1e999');
    const error = refusal(frameBuffer(json, new Uint8Array(8)));
    expect(error.message).toMatch(/scale/);
    expect(error.frame).toEqual({ id: 1, serial: 7 });
  });

  it.each([
    ['scale 0', { scale: 0 }, /scale/],
    ['scale 0.5', { scale: 0.5 }, /scale/],
    ['scale 4.5', { scale: 4.5 }, /scale/],
    ['scale 5', { scale: 5 }, /scale/],
    ['a scale that is text', { scale: '2' }, /scale/],
    ['NaN, which JSON writes as null', { scale: Number.NaN }, /scale/],
    ['no scale', { scale: undefined }, /scale/],
    ['an empty buffer', { width: 0 }, /size/],
    ['a buffer over 16384', { height: 16_385 }, /size/],
    ['no rectangles', { rects: [] }, /count/],
    ['257 rectangles', { rects: Array(257).fill(header.rects[0]) }, /count/],
    [
      'a rectangle past the right edge',
      { rects: [{ x: 95, y: 0, width: 10, height: 1, len: 8 }] },
      /outside/,
    ],
    [
      'a rectangle past the bottom',
      { rects: [{ x: 0, y: 45, width: 1, height: 6, len: 8 }] },
      /outside/,
    ],
    ['an empty rectangle', { rects: [{ x: 0, y: 0, width: 0, height: 1, len: 8 }] }, /outside/],
    [
      'a fractional rectangle',
      { rects: [{ x: 0.5, y: 0, width: 1, height: 1, len: 8 }] },
      /out of range/,
    ],
    [
      'a block without its size',
      { rects: [{ x: 0, y: 0, width: 1, height: 1, len: 3 }] },
      /block length/,
    ],
    [
      'a block past the payload',
      { rects: [{ x: 0, y: 0, width: 1, height: 1, len: 9 }] },
      /block length/,
    ],
    [
      'blocks that leave payload over',
      { rects: [{ x: 0, y: 0, width: 1, height: 1, len: 4 }] },
      /fill/,
    ],
  ])('refuses %s but can still acknowledge it', (_, change, reason) => {
    const error = refusal(frameBuffer({ ...header, ...change }, new Uint8Array(8)));
    expect(error.message).toMatch(reason);
    expect(error.frame).toEqual({ id: 1, serial: 7 });
  });
});

describe('parseControlMessage', () => {
  it('reads the messages of the contract', () => {
    expect(
      parseControlMessage({
        type: 'surface',
        id: 2,
        role: 'popup',
        parent: 1,
        x: -4,
        y: 9,
        width: 80,
        height: 40,
      }),
    ).toEqual({
      type: 'surface',
      id: 2,
      role: 'popup',
      parent: 1,
      x: -4,
      y: 9,
      width: 80,
      height: 40,
    });
    expect(parseControlMessage({ type: 'closed', id: 2 })).toEqual({ type: 'closed', id: 2 });
    expect(parseControlMessage({ type: 'cursor', shape: 'nwse-resize' })).toEqual({
      type: 'cursor',
      shape: 'nwse-resize',
    });
    expect(
      parseControlMessage({
        type: 'text_input',
        id: 1,
        active: true,
        x: 3,
        y: 4,
        width: 1,
        height: 18,
      }),
    ).toMatchObject({ active: true, height: 18 });
    expect(parseControlMessage({ type: 'focus', focused: false })).toEqual({
      type: 'focus',
      focused: false,
    });
    expect(parseControlMessage({ type: 'inset', topInset: 0, isFullscreen: true })).toEqual({
      type: 'inset',
      topInset: 0,
      hasButtons: false,
      isFullscreen: true,
    });
    expect(parseControlMessage({ type: 'inset', topInset: 28, hasButtons: true })).toEqual({
      type: 'inset',
      topInset: 28,
      hasButtons: true,
      isFullscreen: false,
    });
  });

  it('takes who operates this computer, with no more of it than the bar shows', () => {
    const around = { type: 'session', language: 'en', platform: 'windows' } as const;
    const shown = {
      id: 'g1',
      name: 'Side by Side',
      peerLabel: 'Mia Chen',
      connected: true,
      requestedAt: '2026-12-20T06:00:00Z',
      allowedAt: undefined,
      startedAt: '2026-12-20T06:01:00Z',
    };
    const told = { ...shown, slug: 'side-by-side', peerDetail: 'x', until: 'later' };
    expect(parseControlMessage({ ...around, grant: told })).toEqual({ ...around, grant: shown });
    expect(parseControlMessage({ ...around, grant: null })).toEqual({ ...around, grant: null });
    expect(parseControlMessage({ ...around, grant: { ...shown, id: 1 } })).toBeNull();
    expect(parseControlMessage({ ...around, grant: { ...shown, requestedAt: 'x' } })).toBeNull();
    expect(parseControlMessage({ ...around, grant: null, language: 'fr' })).toBeNull();
  });

  it('takes whose computer a linked window shows, a line of bounded length', () => {
    const around = { type: 'linked', language: 'ja', platform: 'macos' } as const;
    expect(parseControlMessage({ ...around, label: 'Ada', plugin: 'x' })).toEqual({
      ...around,
      label: 'Ada',
    });
    const long = parseControlMessage({ ...around, label: `A\nda ${'z'.repeat(500)}` });
    expect(long).toEqual({ ...around, label: `A da ${'z'.repeat(75)}` });
    // The bar stands whatever the name.
    expect(parseControlMessage({ ...around, label: '' })).toEqual({ ...around, label: '' });
    expect(parseControlMessage({ ...around, label: 7 })).toBeNull();
    expect(parseControlMessage({ ...around, label: 'Ada', language: 'fr' })).toBeNull();
    expect(parseControlMessage({ ...around, label: 'Ada', platform: 'linux' })).toBeNull();
  });

  it('takes whether the app sounds and whether it is muted, which it cannot be at once', () => {
    const said = { type: 'sound', language: 'zh-CN', platform: 'macos' } as const;
    for (const [audible, muted] of [
      [true, false],
      [false, false],
      [false, true],
    ]) {
      expect(parseControlMessage({ ...said, audible, muted })).toEqual({ ...said, audible, muted });
    }
    expect(parseControlMessage({ ...said, audible: true, muted: true })).toEqual({
      ...said,
      audible: false,
      muted: true,
    });
  });

  it.each([
    ['no word on whether it sounds', { audible: undefined }],
    ['a number for it', { audible: 1 }],
    ['no word on whether it is muted', { muted: undefined }],
    ['text for it', { muted: 'false' }],
    ['a language the page has no words in', { language: 'fr' }],
    ['another system', { platform: 'linux' }],
  ])('refuses a sound message with %s', (_, changes) => {
    const said = { type: 'sound', audible: true, muted: false, language: 'en', platform: 'macos' };
    expect(parseControlMessage(said)).not.toBeNull();
    expect(parseControlMessage({ ...said, ...changes })).toBeNull();
  });

  it('takes a toplevel without a parent field', () => {
    expect(
      parseControlMessage({
        type: 'surface',
        id: 1,
        role: 'toplevel',
        x: 0,
        y: 0,
        width: 10,
        height: 10,
      }),
    ).toMatchObject({ parent: null });
  });

  it.each([
    ['an unknown type', { type: 'eval', code: 'x' }],
    ['a cursor that is not a known shape', { type: 'cursor', shape: 'url(evil.png), auto' }],
    [
      'a role that is not known',
      { type: 'surface', id: 1, role: 'window', x: 0, y: 0, width: 1, height: 1 },
    ],
    [
      'a surface over the size limit',
      { type: 'surface', id: 1, role: 'popup', x: 0, y: 0, width: 16_385, height: 1 },
    ],
    [
      'a position past i32',
      { type: 'surface', id: 1, role: 'popup', x: 2 ** 31, y: 0, width: 1, height: 1 },
    ],
    [
      'a caret that is not a number',
      { type: 'text_input', id: 1, active: true, x: '1', y: 0, width: 1, height: 1 },
    ],
    ['focus that is not a boolean', { type: 'focus', focused: 'yes' }],
    ['an id past u32', { type: 'closed', id: 2 ** 32 }],
    ['an array', ['surface']],
    ['an inset below zero', { type: 'inset', topInset: -1 }],
    ['an inset past the limit', { type: 'inset', topInset: 257 }],
    ['an inset that is not a whole number', { type: 'inset', topInset: 2.5 }],
    ['an inset without its value', { type: 'inset' }],
    ['nothing', null],
  ])('ignores %s', (_, message) => {
    expect(parseControlMessage(message)).toBeNull();
  });
});

describe('the folder picker messages', () => {
  const picker = {
    type: 'picker',
    request: 7,
    title: 'Select a folder',
    acceptLabel: 'Select',
    multiple: false,
    language: 'zh-TW',
    platform: 'macos',
  };

  it('reads a request for folders and its withdrawal', () => {
    expect(parseControlMessage(picker)).toEqual(picker);
    expect(parseControlMessage({ type: 'picker_closed', request: 7 })).toEqual({
      type: 'picker_closed',
      request: 7,
    });
  });

  it('takes a chooser without an accept label, and an empty label as none', () => {
    const { acceptLabel: _, ...unlabelled } = picker;
    expect(parseControlMessage(unlabelled)).toMatchObject({ acceptLabel: null });
    expect(parseControlMessage({ ...picker, acceptLabel: '' })).toMatchObject({
      acceptLabel: null,
    });
  });

  it('never refuses a picker for its wording: Linux would wait for an answer forever', () => {
    const parsed = parseControlMessage({
      ...picker,
      title: `Pick\nthis\u0007 ${'x'.repeat(5000)}`,
      acceptLabel: 'y'.repeat(500),
    });
    expect(parsed).toMatchObject({ type: 'picker' });
    if (parsed?.type !== 'picker') throw new Error('not a picker');
    expect(parsed.title.startsWith('Pick this ')).toBe(true);
    expect([...parsed.title]).toHaveLength(1024);
    expect(parsed.acceptLabel).toHaveLength(128);
  });

  it.each([
    ['a request past u32', { ...picker, request: 2 ** 32 }],
    ['a request that is not a number', { ...picker, request: '7' }],
    ['a title that is not text', { ...picker, title: 7 }],
    ['several that is not a boolean', { ...picker, multiple: 'yes' }],
    ['a language the app does not speak', { ...picker, language: 'fr' }],
    ['a platform the shell does not run on', { ...picker, platform: 'linux' }],
    ['a withdrawal without its request', { type: 'picker_closed' }],
  ])('ignores %s', (_, message) => {
    expect(parseControlMessage(message)).toBeNull();
  });
});

describe('parseAttached', () => {
  it('accepts the two platforms only', () => {
    expect(parseAttached({ platform: 'macos', window: 4, topInset: 28 })).toEqual({
      platform: 'macos',
      app: 'claude',
      window: 4,
      topInset: 28,
    });
    expect(parseAttached({ platform: 'linux', window: 4 })).toBeNull();
    expect(parseAttached({ platform: 'windows' })).toBeNull();
  });

  it('takes the window as Claude Desktop’s unless the shell says it is Chrome’s', () => {
    const answer = { platform: 'macos', window: 1 };
    expect(parseAttached({ ...answer, app: 'chrome' })).toMatchObject({ app: 'chrome' });
    expect(parseAttached({ ...answer, app: 'claude' })).toMatchObject({ app: 'claude' });
    expect(parseAttached({ ...answer, app: 'safari' })).toBeNull();
  });

  it('takes no title strip when the shell names none, and refuses a strange one', () => {
    expect(parseAttached({ platform: 'windows', window: 1 })).toMatchObject({ topInset: 0 });
    for (const topInset of [-1, 1.5, 257, '28', null]) {
      expect(
        parseAttached({ platform: 'macos', window: 1, topInset }),
        String(topInset),
      ).toBeNull();
    }
  });
});

describe('text sent to Linux', () => {
  it('counts UTF-8 bytes as Linux does', () => {
    expect(utf8Length('abc')).toBe(3);
    expect(utf8Length('é')).toBe(2);
    expect(utf8Length('你好')).toBe(6);
    expect(utf8Length('😀')).toBe(4);
  });

  it('replaces lone surrogates, which Rust strings cannot hold', () => {
    expect(sendableText('a\uD800b\uDC00c😀')).toBe('a�b�c😀');
  });

  it('cuts text past the limit at a character boundary', () => {
    const text = sendableText('😀'.repeat(MAX_TEXT_BYTES));
    expect(utf8Length(text)).toBeLessThanOrEqual(MAX_TEXT_BYTES);
    expect(utf8Length(text)).toBeGreaterThan(MAX_TEXT_BYTES - 4);
    expect(text.endsWith('😀')).toBe(true);
  });
});
