import type { PluginPlace } from '@/ipc/types';

// Bridge 1 between a plugin's page and the app (docs/desktop.md, 插件畫面). The page is someone
// else's code: everything it sends is read here, top-level keys only, before anything acts on it.

export const BRIDGE = 1;
export const CONNECT = 'cm-plugin:connect';
export const PORT = 'cm-plugin:port';

/** What `plugin.uiCall` carries at most, in UTF-8 bytes (cm-proto's limit). */
export const MAX_MESSAGE_BYTES = 1024 * 1024;
export const MAX_ID_LENGTH = 64;
export const MAX_SENDS_PER_SECOND = 30;
/** Messages from the plugin kept for a page that hasn't connected yet. */
export const MAX_HELD_MESSAGES = 32;
export const MAX_HELD_BYTES = 4 * 1024 * 1024;
/** How long a loaded page may take to connect. */
export const CONNECT_TIMEOUT = 10_000;

export type MessageId = string | number;

export type SendError = 'too-large' | 'too-often' | 'not-running' | 'failed';

export interface PluginAppearance {
  theme: 'light' | 'dark';
  locale: 'zh-TW' | 'zh-CN' | 'en' | 'ja';
  reducedMotion: boolean;
  /** `--cm-*` names and their computed values. */
  variables: Record<string, string>;
}

export type AppMessage =
  | { type: 'init'; page: string; where: PluginPlace; appearance: PluginAppearance }
  | { type: 'appearance'; appearance: PluginAppearance }
  | { type: 'message'; json: string }
  | { type: 'sent'; id: MessageId; error?: SendError };

export type PageMessage =
  | { type: 'message'; id: MessageId; json: string }
  | { type: 'height'; px: number };

/** Where a page reports its height; elsewhere it fills what it is given. */
export const SIZED_PLACES: ReadonlySet<PluginPlace> = new Set(['settings', 'toolbar']);

/** Height limits in px: before the page says, and the least and most it gets. */
export const HEIGHTS: Readonly<
  Partial<Record<PluginPlace, { initial: number; min: number; max: number }>>
> = {
  settings: { initial: 320, min: 80, max: 1200 },
  toolbar: { initial: 240, min: 80, max: 560 },
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** The bridge version a window message asks to connect with, or null when it is no connect. */
export function readConnect(data: unknown): number | null {
  if (!isRecord(data) || data.type !== CONNECT) return null;
  const { bridge } = data;
  return typeof bridge === 'number' && Number.isFinite(bridge) ? bridge : null;
}

function isMessageId(value: unknown): value is MessageId {
  return (
    (typeof value === 'string' && value.length <= MAX_ID_LENGTH) || Number.isSafeInteger(value)
  );
}

/** What a page sent on its port, or null when it is nothing to act on. */
export function readPageMessage(data: unknown): PageMessage | null {
  if (!isRecord(data)) return null;
  switch (data.type) {
    case 'message': {
      const { id, json } = data;
      return isMessageId(id) && typeof json === 'string' ? { type: 'message', id, json } : null;
    }
    case 'height': {
      const { px } = data;
      return typeof px === 'number' && Number.isFinite(px) ? { type: 'height', px } : null;
    }
    default:
      return null;
  }
}

/** UTF-8 length of `text`, without encoding it; a lone surrogate counts as U+FFFD would. */
export function utf8Length(text: string): number {
  let bytes = 0;
  for (let index = 0; index < text.length; index += 1) {
    const code = text.charCodeAt(index);
    if (code < 0x80) bytes += 1;
    else if (code < 0x800) bytes += 2;
    else if (code >= 0xd800 && code <= 0xdbff && (text.charCodeAt(index + 1) & 0xfc00) === 0xdc00) {
      bytes += 4;
      index += 1;
    } else bytes += 3;
  }
  return bytes;
}

/** Whether `json` is over the limit; text longer in UTF-16 units than the limit always is. */
export function isTooLarge(json: string): boolean {
  return json.length > MAX_MESSAGE_BYTES || utf8Length(json) > MAX_MESSAGE_BYTES;
}

/** The height a page asked for, as whole pixels within the place's limits. */
export function clampHeight(place: PluginPlace, px: number): number | null {
  const limits = HEIGHTS[place];
  if (!limits) return null;
  return Math.min(limits.max, Math.max(limits.min, Math.round(px)));
}

/** The daemon codes that mean the plugin isn't there to take a message. */
const NOT_RUNNING_CODES: ReadonlySet<string> = new Set([
  'plugin_unavailable',
  'not_found',
  'unavailable',
]);

/** What a failed `plugin.uiCall` tells the page. */
export function sendErrorOf(code: string | undefined): SendError {
  if (code === 'rate_limited') return 'too-often';
  if (code !== undefined && NOT_RUNNING_CODES.has(code)) return 'not-running';
  return 'failed';
}
