// What the shell (src-tauri/src/desktop) and this page say to each other; see the
// "殼 ↔ 視窗頁面" section of docs/claude-desktop.md. Everything in it comes from Linux and is
// checked here before the page acts on it.

import type { ShownSession } from '@/features/grants/SessionBar';
import type { DesktopApp } from '@/ipc/types';

export type Platform = 'macos' | 'windows';

export interface Attached {
  platform: Platform;
  /** Whose window it is: Claude Desktop's, or the account's Google Chrome. */
  app: DesktopApp;
  /** The toplevel this window shows. */
  window: number;
  /**
   * The window's own title strip above the toplevel, in logical pixels: on macOS it keeps the
   * traffic lights off Claude's top-left corner; 0 on Windows.
   */
  topInset: number;
}

export type SurfaceRole = 'toplevel' | 'popup';

/** In logical pixels; a popup's position is relative to its toplevel's top-left corner. */
export interface SurfaceMessage {
  type: 'surface';
  id: number;
  role: SurfaceRole;
  parent: number | null;
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The caret of the text field that has focus, relative to its surface. */
export interface TextInputMessage {
  type: 'text_input';
  id: number;
  active: boolean;
  x: number;
  y: number;
  width: number;
  height: number;
}

/** What the app's own parts of the page are written in. */
export type PageLanguage = 'zh-TW' | 'zh-CN' | 'ja' | 'en';

/** Claude Desktop asks the person to choose folders; the page shows its folder picker. */
export interface PickerMessage {
  type: 'picker';
  request: number;
  /** Claude's own title for the chooser, as Claude wrote it (English); may be empty. */
  title: string;
  acceptLabel: string | null;
  multiple: boolean;
  language: PageLanguage;
  platform: Platform;
}

/**
 * Someone else operates this computer through a plugin: the app's bar stands in the strip above
 * Linux's window until `grant` is null. The daemon says who, not Linux.
 */
export interface SessionMessage {
  type: 'session';
  grant: ShownSession | null;
  language: PageLanguage;
  platform: Platform;
}

/**
 * In a linked window: Linux runs on somebody else's computer, whose name the app's bar says in
 * that strip for as long as the window is there. The shell says whose, not Linux.
 */
export interface LinkedMessage {
  type: 'linked';
  label: string;
  language: PageLanguage;
  platform: Platform;
}

/** What the app's bar says. */
export type BarMessage = SessionMessage | LinkedMessage;

/** Whether the app in Linux sounds here now, and whether the person muted it. */
export interface SoundMessage {
  type: 'sound';
  /** Sound came within the last moments; never while it is muted. */
  audible: boolean;
  muted: boolean;
  language: PageLanguage;
  platform: Platform;
}

export type ControlMessage =
  | SurfaceMessage
  | { type: 'closed'; id: number }
  | { type: 'cursor'; shape: CursorShape }
  | TextInputMessage
  | { type: 'focus'; focused: boolean }
  /**
   * The strip above the toplevel came, went or changed: full screen on macOS, or the app's bar.
   * `hasButtons`: the traffic lights lie in it. `isFullscreen` comes on Windows too, which has no
   * strip: a maximized window may cover the whole screen as well.
   */
  | { type: 'inset'; topInset: number; hasButtons: boolean; isFullscreen: boolean }
  | BarMessage
  | SoundMessage
  | PickerMessage
  /** Linux withdrew the chooser, or the shell answered it. */
  | { type: 'picker_closed'; request: number };

export interface FrameRect {
  x: number;
  y: number;
  width: number;
  height: number;
  /** Bytes of this rectangle's LZ4 block in the payload, its size prefix included. */
  len: number;
}

export interface FrameHeader {
  id: number;
  serial: number;
  /** Buffer pixels per logical pixel, 1 to 4: whole on macOS, Windows' own (1.25) on Windows. */
  scale: number;
  width: number;
  height: number;
  rects: FrameRect[];
}

export interface Frame {
  header: FrameHeader;
  /** The rectangles' blocks, one after another. */
  payload: Uint8Array;
}

export type WindowCommand = 'close' | 'minimize' | 'quit';

/** Linux button codes. */
export const BUTTON = { left: 272, right: 273, middle: 274, back: 275, forward: 276 } as const;

/** Where the pointer was, in its surface's logical pixels, and when: an event's `timeStamp`. */
export interface PointerPoint {
  x: number;
  y: number;
  time: number;
}

export interface PointerMotion extends PointerPoint {
  type: 'pointer_motion';
  id: number;
  /** The points the pointer really passed since the message before, oldest first. */
  trail?: PointerPoint[];
}

export type InputMessage =
  | PointerMotion
  | { type: 'pointer_leave'; id: number }
  | { type: 'pointer_button'; id: number; button: number; pressed: boolean }
  | { type: 'scroll'; id: number; dx: number; dy: number; discrete: boolean }
  /** `time`, as a point's: missing for what this page types or lets go of by itself. */
  | { type: 'key'; code: number; pressed: boolean; time?: number }
  | { type: 'preedit'; text: string; cursor_begin: number; cursor_end: number; time?: number }
  | { type: 'commit'; text: string; time?: number };

/** As `cm-desktop-wire` allows. */
export const LIMITS = {
  bufferSide: 16_384,
  frameRects: 256,
  scale: 4,
  frameHeaderBytes: 64 * 1024,
  surfaces: 64,
  /** What the shell takes from the page: events per call, pointer and scroll magnitudes. */
  inputEvents: 256,
  topInset: 256,
  position: 2 * 16_384,
  scroll: 100_000,
  /** As `cm-desktop-wire` allows a `trail`. */
  pointerTrail: 64,
  /** As `cm-desktop-wire` allows a chooser's title and accept label, in characters. */
  pickerTitle: 1024,
  pickerLabel: 128,
  /** As the shell cuts the name of whoever's computer it is. */
  linkedLabel: 80,
} as const;

const PAGE_LANGUAGES: ReadonlySet<string> = new Set(['zh-TW', 'zh-CN', 'ja', 'en']);

const CURSOR_SHAPES = [
  'default',
  'context-menu',
  'help',
  'pointer',
  'progress',
  'wait',
  'cell',
  'crosshair',
  'text',
  'vertical-text',
  'alias',
  'copy',
  'move',
  'no-drop',
  'not-allowed',
  'grab',
  'grabbing',
  'e-resize',
  'n-resize',
  'ne-resize',
  'nw-resize',
  's-resize',
  'se-resize',
  'sw-resize',
  'w-resize',
  'ew-resize',
  'ns-resize',
  'nesw-resize',
  'nwse-resize',
  'col-resize',
  'row-resize',
  'all-scroll',
  'zoom-in',
  'zoom-out',
  'none',
] as const;

export type CursorShape = (typeof CURSOR_SHAPES)[number];

const CURSOR_SET: ReadonlySet<string> = new Set(CURSOR_SHAPES);
const I32_MAX = 2_147_483_647;

type Fields = Record<string, unknown>;

function isRecord(value: unknown): value is Fields {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isUint(value: unknown, max: number): value is number {
  return Number.isSafeInteger(value) && (value as number) >= 0 && (value as number) <= max;
}

function isInt32(value: unknown): value is number {
  return Number.isSafeInteger(value) && Math.abs(value as number) <= I32_MAX;
}

const isId = (value: unknown): value is number => isUint(value, 0xffff_ffff);
const isSide = (value: unknown): value is number => isUint(value, LIMITS.bufferSide);
const isLanguage = (value: unknown): value is PageLanguage =>
  typeof value === 'string' && PAGE_LANGUAGES.has(value);
const isPlatform = (value: unknown): value is Platform => value === 'macos' || value === 'windows';

function isScale(value: unknown): value is number {
  return Number.isFinite(value) && (value as number) >= 1 && (value as number) <= LIMITS.scale;
}

/** A JSON message from the shell, or null when it is not one this page knows. */
export function parseControlMessage(value: unknown): ControlMessage | null {
  if (!isRecord(value)) return null;
  switch (value.type) {
    case 'surface': {
      const { id, role, parent, x, y, width, height } = value;
      if (!isId(id) || (role !== 'toplevel' && role !== 'popup')) return null;
      if (parent !== undefined && parent !== null && !isId(parent)) return null;
      if (!isInt32(x) || !isInt32(y) || !isSide(width) || !isSide(height)) return null;
      return { type: 'surface', id, role, parent: parent ?? null, x, y, width, height };
    }
    case 'closed':
      return isId(value.id) ? { type: 'closed', id: value.id } : null;
    case 'cursor':
      return typeof value.shape === 'string' && CURSOR_SET.has(value.shape)
        ? { type: 'cursor', shape: value.shape as CursorShape }
        : null;
    case 'text_input': {
      const { id, active, x, y, width, height } = value;
      if (!isId(id) || typeof active !== 'boolean') return null;
      if (!isInt32(x) || !isInt32(y) || !isSide(width) || !isSide(height)) return null;
      return { type: 'text_input', id, active, x, y, width, height };
    }
    case 'focus':
      return typeof value.focused === 'boolean' ? { type: 'focus', focused: value.focused } : null;
    case 'inset':
      return isUint(value.topInset, LIMITS.topInset)
        ? {
            type: 'inset',
            topInset: value.topInset,
            hasButtons: value.hasButtons === true,
            isFullscreen: value.isFullscreen === true,
          }
        : null;
    case 'session':
      return parseSession(value);
    case 'linked': {
      const { label, language, platform } = value;
      if (typeof label !== 'string' || !isLanguage(language) || !isPlatform(platform)) return null;
      return { type: 'linked', label: shownText(label, LIMITS.linkedLabel), language, platform };
    }
    case 'sound': {
      const { audible, muted, language, platform } = value;
      if (typeof audible !== 'boolean' || typeof muted !== 'boolean') return null;
      if (!isLanguage(language) || !isPlatform(platform)) return null;
      return { type: 'sound', audible: audible && !muted, muted, language, platform };
    }
    case 'picker':
      return parsePicker(value);
    case 'picker_closed':
      return isId(value.request) ? { type: 'picker_closed', request: value.request } : null;
    default:
      return null;
  }
}

function parsePicker(value: Fields): PickerMessage | null {
  const { request, title, acceptLabel = null, multiple, language, platform } = value;
  if (!isId(request) || typeof multiple !== 'boolean') return null;
  if (typeof title !== 'string' || (acceptLabel !== null && typeof acceptLabel !== 'string')) {
    return null;
  }
  if (!isLanguage(language) || !isPlatform(platform)) return null;
  return {
    type: 'picker',
    request,
    title: shownText(title, LIMITS.pickerTitle),
    acceptLabel: acceptLabel === null ? null : shownText(acceptLabel, LIMITS.pickerLabel) || null,
    multiple,
    language,
    platform,
  };
}

function parseSession(value: Fields): SessionMessage | null {
  const { grant, language, platform } = value;
  if (!isLanguage(language) || !isPlatform(platform)) return null;
  if (grant === null) return { type: 'session', grant, language, platform };
  if (!isRecord(grant)) return null;
  const { id, name, peerLabel, connected, requestedAt, allowedAt, startedAt } = grant;
  if (typeof id !== 'string' || typeof name !== 'string' || typeof peerLabel !== 'string') {
    return null;
  }
  if (typeof connected !== 'boolean' || !isTime(requestedAt)) return null;
  return {
    type: 'session',
    grant: {
      id,
      name,
      peerLabel,
      connected,
      requestedAt,
      allowedAt: isTime(allowedAt) ? allowedAt : undefined,
      startedAt: isTime(startedAt) ? startedAt : undefined,
    },
    language,
    platform,
  };
}

const isTime = (value: unknown): value is string =>
  typeof value === 'string' && !Number.isNaN(Date.parse(value));

// biome-ignore lint/suspicious/noControlCharactersInRegex: they are what it removes
const CONTROL = /[\u0000-\u001f\u007f-\u009f]+/g;

/**
 * Somebody's words for a single line: control characters become spaces and the text stops at
 * `max` characters. Nothing is refused for its wording, or Linux would wait forever for a picker.
 */
function shownText(text: string, max: number): string {
  const line = text
    .slice(0, max * 2)
    .replace(CONTROL, ' ')
    .trim();
  const characters = [...line];
  return characters.length <= max ? line : characters.slice(0, max).join('');
}

export class FrameError extends Error {
  override readonly name = 'FrameError';

  /** The frame's id and serial when they could be read, so it can still be acknowledged. */
  constructor(
    message: string,
    readonly frame?: { id: number; serial: number },
  ) {
    super(message);
  }
}

const headerDecoder = new TextDecoder('utf-8', { fatal: true });

/**
 * Splits a frame message, `[u32 LE header length][JSON header][payload]`, and checks its header:
 * the buffer's size and scale, every rectangle inside the buffer, and blocks that fill the
 * payload exactly. Pixels are checked when they are decompressed.
 */
export function parseFrame(buffer: ArrayBuffer): Frame {
  if (buffer.byteLength < 4) throw new FrameError('frame shorter than its header length');
  const headerLength = new DataView(buffer).getUint32(0, true);
  if (headerLength > LIMITS.frameHeaderBytes || headerLength > buffer.byteLength - 4) {
    throw new FrameError('frame header length out of range');
  }
  let json: unknown;
  try {
    json = JSON.parse(headerDecoder.decode(new Uint8Array(buffer, 4, headerLength)));
  } catch {
    throw new FrameError('frame header is not JSON');
  }
  const payload = new Uint8Array(buffer, 4 + headerLength);
  return { header: checkHeader(json, payload.length), payload };
}

function checkHeader(value: unknown, payloadLength: number): FrameHeader {
  if (!isRecord(value)) throw new FrameError('frame header is not an object');
  const { id, serial, scale, width, height, rects } = value;
  if (!isId(id) || !isUint(serial, Number.MAX_SAFE_INTEGER)) {
    throw new FrameError('frame id or serial out of range');
  }
  const refuse = (reason: string) => new FrameError(reason, { id, serial });
  if (!isScale(scale)) throw refuse('frame scale out of range');
  if (!isSide(width) || !isSide(height) || width < 1 || height < 1) {
    throw refuse('frame size out of range');
  }
  if (!Array.isArray(rects) || rects.length < 1 || rects.length > LIMITS.frameRects) {
    throw refuse('frame rectangle count out of range');
  }
  let total = 0;
  const checked: FrameRect[] = [];
  for (const rect of rects as unknown[]) {
    if (!isRecord(rect)) throw refuse('frame rectangle is not an object');
    const { x, y, width: rectWidth, height: rectHeight, len } = rect;
    if (!isSide(x) || !isSide(y) || !isSide(rectWidth) || !isSide(rectHeight)) {
      throw refuse('frame rectangle out of range');
    }
    if (rectWidth < 1 || rectHeight < 1 || x + rectWidth > width || y + rectHeight > height) {
      throw refuse('frame rectangle outside the buffer');
    }
    if (!isUint(len, payloadLength) || len < 4) throw refuse('frame block length out of range');
    total += len;
    checked.push({ x, y, width: rectWidth, height: rectHeight, len });
  }
  if (total !== payloadLength) throw refuse('frame blocks do not fill the payload');
  return { id, serial, scale, width, height, rects: checked };
}

/** Whether the shell's attach answer is one this page understands. */
export function parseAttached(value: unknown): Attached | null {
  if (!isRecord(value)) return null;
  const { platform, window, topInset = 0, app = 'claude' } = value;
  if (!isPlatform(platform) || !isId(window)) return null;
  if (!isUint(topInset, LIMITS.topInset) || (app !== 'claude' && app !== 'chrome')) return null;
  return { platform, app, window, topInset };
}

/** Composed text Linux takes in one preedit or commit, in UTF-8 bytes. */
export const MAX_TEXT_BYTES = 64 * 1024;

const LONE_SURROGATE = /[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/g;

/**
 * Text Linux can take: lone surrogates (which Rust strings cannot hold) become U+FFFD, and text
 * past the limit is cut at a character boundary.
 */
export function sendableText(text: string): string {
  const clean = text.replace(LONE_SURROGATE, '\uFFFD');
  if (clean.length * 3 <= MAX_TEXT_BYTES) return clean;
  let bytes = 0;
  let end = 0;
  for (const character of clean) {
    bytes += utf8Length(character);
    if (bytes > MAX_TEXT_BYTES) break;
    end += character.length;
  }
  return clean.slice(0, end);
}

/** The UTF-8 length of a string, as Linux counts preedit offsets. */
export function utf8Length(text: string): number {
  let bytes = 0;
  for (let index = 0; index < text.length; index++) {
    const unit = text.charCodeAt(index);
    if (unit < 0x80) bytes += 1;
    else if (unit < 0x800) bytes += 2;
    else if (unit >= 0xd800 && unit <= 0xdbff && index + 1 < text.length) {
      const next = text.charCodeAt(index + 1);
      if (next >= 0xdc00 && next <= 0xdfff) {
        bytes += 4;
        index++;
      } else {
        bytes += 3;
      }
    } else {
      bytes += 3;
    }
  }
  return bytes;
}
