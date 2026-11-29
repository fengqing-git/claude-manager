// The server's Turnstile page (docs/api.md §1.4) talks to the app only through postMessage. A
// message counts only when it comes from that page's window, from the server's own origin, and
// has the expected shape; anything else is ignored.

export type TurnstileAction = 'register' | 'login';

export type TurnstileMessage =
  | { type: 'token'; token: string }
  | { type: 'expired' }
  | { type: 'error'; code: string | null };

/** Tokens are a few hundred characters; anything far longer is not one. */
const MAX_TOKEN_LENGTH = 4096;
const MAX_CODE_LENGTH = 64;

/** The origin of a URL, or null when it isn't one. */
export function originOf(url: string): string | null {
  try {
    const { origin } = new URL(url);
    return origin === 'null' ? null : origin;
  } catch {
    return null;
  }
}

export interface TurnstileUrlOptions {
  action: TurnstileAction;
  lang: 'zh-TW' | 'en';
  theme: 'light' | 'dark';
  /** Where the app runs, so the page can answer to it alone. */
  origin: string;
}

/**
 * The page with the widget, keeping whatever the daemon put in its query. Null unless it is an
 * http(s) page on the server's own origin, since its messages would be refused anyway.
 */
export function turnstileUrl(
  pageUrl: string,
  serverUrl: string,
  options: TurnstileUrlOptions,
): string | null {
  const server = originOf(serverUrl);
  let url: URL;
  try {
    url = new URL(pageUrl);
  } catch {
    return null;
  }
  if (!server || url.origin !== server || !/^https?:$/.test(url.protocol)) return null;
  url.searchParams.set('action', options.action);
  url.searchParams.set('lang', options.lang);
  url.searchParams.set('theme', options.theme);
  url.searchParams.set('origin', options.origin);
  return url.toString();
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** What a message from the Turnstile page says, or null when it isn't one to trust. */
export function readTurnstileMessage(
  event: Pick<MessageEvent, 'origin' | 'source' | 'data'>,
  serverOrigin: string | null,
  frame: Window | null | undefined,
): TurnstileMessage | null {
  if (!serverOrigin || !frame || event.source !== frame || event.origin !== serverOrigin) {
    return null;
  }
  const { data } = event;
  if (!isPlainObject(data)) return null;
  switch (data.type) {
    case 'cm-turnstile': {
      const { token } = data;
      if (typeof token !== 'string' || token.length === 0 || token.length > MAX_TOKEN_LENGTH) {
        return null;
      }
      return { type: 'token', token };
    }
    case 'cm-turnstile-expired':
      return { type: 'expired' };
    case 'cm-turnstile-error': {
      const { code } = data;
      return {
        type: 'error',
        code: typeof code === 'string' && code.length <= MAX_CODE_LENGTH ? code : null,
      };
    }
    default:
      return null;
  }
}
