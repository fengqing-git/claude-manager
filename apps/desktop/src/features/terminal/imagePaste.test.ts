import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { TerminalSession } from '@/ipc/client';
import { pretendPlatform } from '@/test/fixtures';
import { imagePaste } from './imagePaste';

let element: HTMLDivElement;
let input: HTMLTextAreaElement;
let session: TerminalSession;
let enabled: boolean;
let image: ReturnType<typeof imagePaste>;
const onError = vi.fn();
const pasteText = vi.fn();

function png() {
  return Uint8Array.from(
    atob(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==',
    ),
    (character) => character.charCodeAt(0),
  );
}

function paste(
  file: { type: string; size: number; arrayBuffer: () => Promise<ArrayBuffer> } | null,
  text = '',
  types = text ? ['text/plain'] : [],
) {
  const event = new Event('paste', { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'clipboardData', {
    value: {
      items: file ? [{ kind: 'file', type: file.type, getAsFile: () => file }] : [],
      types,
      getData: () => text,
    },
  });
  input.dispatchEvent(event);
  return event;
}

beforeEach(() => {
  element = document.createElement('div');
  input = document.createElement('textarea');
  element.append(input);
  document.body.append(element);
  input.focus();
  enabled = true;
  session = {
    write: vi.fn(),
    resize: vi.fn(),
    ack: vi.fn(),
    close: vi.fn(),
    pasteImage: vi.fn().mockResolvedValue(undefined),
    captureClipboardImage: vi.fn().mockResolvedValue(png()),
  };
  onError.mockClear();
  pasteText.mockClear();
  image = imagePaste({
    element,
    session: () => session,
    enabled: () => enabled,
    pasteText,
    onError,
  });
});

afterEach(() => {
  image.dispose();
  element.remove();
});

it('sends PNG bytes only to the captured focused session, without Enter', async () => {
  const bytes = png();
  expect(
    paste({ type: 'image/png', size: bytes.length, arrayBuffer: async () => bytes.buffer })
      .defaultPrevented,
  ).toBe(true);
  await vi.waitFor(() =>
    expect(session.pasteImage).toHaveBeenCalledWith(bytes, expect.any(Function)),
  );
  expect(session.write).not.toHaveBeenCalled();
});

it('keeps ordinary text paste and shell paste unchanged', async () => {
  expect(paste(null, 'hello').defaultPrevented).toBe(false);
  expect(session.captureClipboardImage).not.toHaveBeenCalled();
  expect(pasteText).not.toHaveBeenCalled();
  expect(session.write).not.toHaveBeenCalled();
  enabled = false;
  const bytes = png();
  expect(
    paste({ type: 'image/png', size: bytes.length, arrayBuffer: async () => bytes.buffer })
      .defaultPrevented,
  ).toBe(false);
  await Promise.resolve();
  expect(session.pasteImage).not.toHaveBeenCalled();
  expect(session.captureClipboardImage).not.toHaveBeenCalled();
});

it('prefers a native screenshot over the accompanying file URL text', async () => {
  const event = paste(null, 'file:///private/tmp/owned-screenshot.png', [
    'text/plain',
    'text/uri-list',
  ]);
  expect(event.defaultPrevented).toBe(true);
  await vi.waitFor(() =>
    expect(session.pasteImage).toHaveBeenCalledWith(png(), expect.any(Function)),
  );
  expect(pasteText).not.toHaveBeenCalled();
  expect(session.write).not.toHaveBeenCalled();
});

it('keeps file URL text when the native pasteboard has no image', async () => {
  vi.mocked(session.captureClipboardImage).mockResolvedValue(null);
  const text = 'file:///private/tmp/owned-document.txt';
  expect(paste(null, text).defaultPrevented).toBe(true);
  await vi.waitFor(() => expect(pasteText).toHaveBeenCalledWith(text));
  expect(session.pasteImage).not.toHaveBeenCalled();
  expect(session.write).not.toHaveBeenCalled();
});

it('recognizes the physical Mac paste key in another layout without forwarding keypress', async () => {
  pretendPlatform('mac');
  const down = new KeyboardEvent('keydown', {
    key: 'м',
    code: 'KeyV',
    ctrlKey: true,
    cancelable: true,
  });
  const press = new KeyboardEvent('keypress', {
    key: '\x16',
    code: 'KeyV',
    ctrlKey: true,
    cancelable: true,
  });
  expect(image.key(down)).toBe(true);
  expect(image.key(press)).toBe(true);
  expect(down.defaultPrevented).toBe(true);
  expect(press.defaultPrevented).toBe(true);
  await vi.waitFor(() => expect(session.pasteImage).toHaveBeenCalledTimes(1));
  expect(session.captureClipboardImage).toHaveBeenCalledTimes(1);
  expect(session.write).not.toHaveBeenCalled();
});

it('handles a Mac IME control byte even when no keydown event was delivered', async () => {
  pretendPlatform('mac');
  expect(image.input('\x16')).toBe(true);
  await vi.waitFor(() => expect(session.pasteImage).toHaveBeenCalledTimes(1));
  expect(session.captureClipboardImage).toHaveBeenCalledTimes(1);
  expect(session.write).not.toHaveBeenCalled();
});

it('handles a lone IME keypress once if the keydown never reached xterm', async () => {
  pretendPlatform('mac');
  expect(
    image.key(new KeyboardEvent('keypress', { key: '\x16', code: 'KeyV', ctrlKey: true })),
  ).toBe(true);
  expect(image.input('\x16')).toBe(true);
  await vi.waitFor(() => expect(session.pasteImage).toHaveBeenCalledTimes(1));
  expect(session.captureClipboardImage).toHaveBeenCalledTimes(1);
  expect(session.write).not.toHaveBeenCalled();
});

it('does not capture twice when a handled keydown also emits terminal data', async () => {
  pretendPlatform('mac');
  image.key(new KeyboardEvent('keydown', { key: 'v', code: 'KeyV', ctrlKey: true }));
  await vi.waitFor(() => expect(session.pasteImage).toHaveBeenCalledTimes(1));
  expect(image.input('\x16')).toBe(true);
  expect(session.captureClipboardImage).toHaveBeenCalledTimes(1);
  image.key(new KeyboardEvent('keyup', { key: 'v', code: 'KeyV', ctrlKey: true }));
  expect(image.input('\x16')).toBe(true);
  await vi.waitFor(() => expect(session.pasteImage).toHaveBeenCalledTimes(2));
  expect(session.write).not.toHaveBeenCalled();
});

it('preserves an IME control byte when native capture reports no image', async () => {
  pretendPlatform('mac');
  vi.mocked(session.captureClipboardImage).mockResolvedValue(null);
  expect(image.input('\x16')).toBe(true);
  await vi.waitFor(() => expect(session.write).toHaveBeenCalledExactlyOnceWith('\x16'));
});

it('only consumes a standalone control byte in a focused Mac Claude terminal', () => {
  pretendPlatform('mac');
  expect(image.input('text\x16')).toBe(false);
  enabled = false;
  expect(image.input('\x16')).toBe(false);
  enabled = true;
  input.blur();
  expect(image.input('\x16')).toBe(false);
  input.focus();
  pretendPlatform('windows');
  expect(image.input('\x16')).toBe(false);
  expect(session.captureClipboardImage).not.toHaveBeenCalled();
});

it('drops an asynchronous file after focus or session changes', async () => {
  let resolve!: (value: ArrayBuffer) => void;
  const pending = new Promise<ArrayBuffer>((done) => {
    resolve = done;
  });
  const original = session;
  paste({ type: 'image/png', size: png().length, arrayBuffer: () => pending });
  session = { ...session, pasteImage: vi.fn() };
  resolve(png().buffer);
  await Promise.resolve();
  await Promise.resolve();
  expect(original.pasteImage).not.toHaveBeenCalled();
  expect(session.pasteImage).not.toHaveBeenCalled();
});

it('cancels a delayed native capture even when focus returns to the same terminal', async () => {
  pretendPlatform('mac');
  let finish!: (png: Uint8Array) => void;
  vi.mocked(session.captureClipboardImage).mockReturnValue(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  image.key(new KeyboardEvent('keydown', { key: 'v', ctrlKey: true, cancelable: true }));
  const elsewhere = document.createElement('button');
  document.body.append(elsewhere);
  elsewhere.focus();
  input.focus();
  finish(png());
  await Promise.resolve();
  await Promise.resolve();
  expect(session.pasteImage).not.toHaveBeenCalled();
  expect(session.write).not.toHaveBeenCalled();
  elsewhere.remove();
});

it('discards a delayed capture when the prompt is submitted or the tab unmounts', async () => {
  pretendPlatform('mac');
  let finish!: (png: Uint8Array) => void;
  vi.mocked(session.captureClipboardImage).mockReturnValue(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  image.key(new KeyboardEvent('keydown', { key: 'v', ctrlKey: true, cancelable: true }));
  image.invalidate();
  finish(png());
  await Promise.resolve();
  await Promise.resolve();
  expect(session.pasteImage).not.toHaveBeenCalled();
});

it('rejects oversized PNG images without reading them', async () => {
  const read = vi.fn();
  paste({ type: 'image/png', size: 8 * 1024 * 1024 + 1, arrayBuffer: read });
  await vi.waitFor(() => expect(onError).toHaveBeenCalledTimes(1));
  expect(read).not.toHaveBeenCalled();
  expect(session.pasteImage).not.toHaveBeenCalled();
});

it('uses the native TIFF conversion without trying to decode raw TIFF in the webview', async () => {
  const read = vi.fn();
  paste({ type: 'image/tiff', size: 12 * 1024 * 1024, arrayBuffer: read });
  await vi.waitFor(() => expect(session.captureClipboardImage).toHaveBeenCalledTimes(1));
  expect(read).not.toHaveBeenCalled();
  expect(session.pasteImage).toHaveBeenCalledWith(png(), expect.any(Function));
});

it('uses native image paste for Mac Control V and preserves it if there is no image', async () => {
  pretendPlatform('mac');
  vi.mocked(session.captureClipboardImage).mockResolvedValue(null);
  const key = new KeyboardEvent('keydown', { key: 'v', ctrlKey: true, cancelable: true });
  expect(image.key(key)).toBe(true);
  expect(key.defaultPrevented).toBe(true);
  await vi.waitFor(() => expect(session.write).toHaveBeenCalledWith('\x16'));
  expect(session.pasteImage).not.toHaveBeenCalled();
});

it('does not change Mac Control V in a shell or Windows paste shortcuts', () => {
  pretendPlatform('mac');
  enabled = false;
  expect(image.key(new KeyboardEvent('keydown', { key: 'v', ctrlKey: true }))).toBe(false);
  pretendPlatform('windows');
  enabled = true;
  expect(image.key(new KeyboardEvent('keydown', { key: 'v', ctrlKey: true }))).toBe(false);
});

it('handles Windows Alt V once while retaining ordinary Control V paste', async () => {
  pretendPlatform('windows');
  expect(image.key(new KeyboardEvent('keydown', { key: 'v', ctrlKey: true }))).toBe(false);
  expect(image.input('\x16')).toBe(false);
  const event = new KeyboardEvent('keydown', {
    key: 'v',
    code: 'KeyV',
    altKey: true,
    cancelable: true,
  });
  expect(image.key(event)).toBe(true);
  expect(event.defaultPrevented).toBe(true);
  expect(image.input('\x1bv')).toBe(true);
  await vi.waitFor(() => expect(session.pasteImage).toHaveBeenCalledTimes(1));
  expect(session.captureClipboardImage).toHaveBeenCalledTimes(1);
  expect(session.write).not.toHaveBeenCalled();
});

it('preserves Windows Alt V without an image and never captures it in a shell', async () => {
  pretendPlatform('windows');
  vi.mocked(session.captureClipboardImage).mockResolvedValue(null);
  expect(image.input('\x1bv')).toBe(true);
  await vi.waitFor(() => expect(session.write).toHaveBeenCalledExactlyOnceWith('\x1bv'));
  enabled = false;
  expect(image.input('\x1bv')).toBe(false);
  expect(image.key(new KeyboardEvent('keydown', { key: 'v', altKey: true }))).toBe(false);
  expect(session.captureClipboardImage).toHaveBeenCalledTimes(1);
});

it('allows only one image in flight and ignores late work after disposal', async () => {
  let resolve!: (value: ArrayBuffer) => void;
  const pending = new Promise<ArrayBuffer>((done) => {
    resolve = done;
  });
  const file = { type: 'image/png', size: png().length, arrayBuffer: vi.fn(() => pending) };
  paste(file);
  paste(file);
  expect(file.arrayBuffer).toHaveBeenCalledTimes(1);
  image.dispose();
  resolve(png().buffer);
  await Promise.resolve();
  await Promise.resolve();
  expect(session.pasteImage).not.toHaveBeenCalled();
});
