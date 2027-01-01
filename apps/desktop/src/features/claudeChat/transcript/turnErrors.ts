// What went wrong, from the words Claude Code gives a turn that ended in an error. They are its
// own, in English, and may change with it: only what it is known to write is told apart, and
// anything else is shown as it came.
import type { ChatItem } from '../chatModel';
import type { KeyInUse } from '../engine/keyInUse';
import { isWindow } from '../limit/limitModel';
import type { SaidProvider } from '../provider';

export type TurnErrorKind =
  | 'overloaded'
  | 'server'
  /** The service holds requests back for a moment; not the account's own limit. */
  | 'busy'
  | 'network'
  /** The certificate it was shown is not one Claude Code trusts: the same again however often. */
  | 'certificate'
  /** Turned away for where it came from: neither a key nor a sign-in changes that. */
  | 'region'
  | 'signIn'
  /** A variable that Codex's settings take a key from is not there: only a terminal has it, say. */
  | 'missingVariable'
  | 'credit'
  /** More than Claude reads at once: compacting the conversation or a shorter message may do. */
  | 'overLength'
  /** The message is that long by itself: there is no conversation yet to compact. */
  | 'messageTooLong'
  /** Compacted as far as it goes, and still too long. */
  | 'tooLong'
  /** A usage window ran out: the daemon says so, never the words. */
  | 'limit';

type Notice = Extract<ChatItem, { kind: 'notice' }>;

const API_ERROR = 'API Error: ';

const has = (words: string, phrases: readonly string[]) =>
  phrases.some((phrase) => words.includes(phrase));

const SIGN_IN = [
  'please run /login',
  'not logged in',
  'oauth token has expired',
  'oauth token revoked',
  'oauth token has been revoked',
  'oauth session expired',
  'failed to authenticate',
  'invalid api key',
];
const LOGIN_ENDED = ['login expired', 'login reached its time limit', 'oauth session expired'];
const TOKEN_ENDED = [
  'oauth token has expired',
  'oauth token revoked',
  'oauth token has been revoked',
];
/** Codex's words for its own sign-in; any others are what the service it asked answered. */
const CODEX_SIGN_IN_ENDED = ['access token could not be refreshed'];
/** What is only said of an account's sign-in, by what the conversation works with since. */
const SIGN_IN_ENDED: Readonly<Record<KeyInUse, readonly string[]>> = {
  api: LOGIN_ENDED,
  token: LOGIN_ENDED,
  service: CODEX_SIGN_IN_ENDED,
  signedInKey: CODEX_SIGN_IN_ENDED,
};
/**
 * What is said of a sign-in that ended and of a key alike: Claude Code words a gateway's
 * `invalid x-api-key` as if nobody were logged in, and a gateway may pass on what its own account
 * was told. A long-lived token is an OAuth token itself, and the one in use is looked at first.
 */
const EITHER: Readonly<Partial<Record<KeyInUse, readonly string[]>>> = {
  api: ['not logged in', ...TOKEN_ENDED],
  token: ['not logged in'],
};
/** Of a refusal that names the region or the way there, as Claude Code, Codex and OpenAI do. */
const REGION = [
  "blocked before it reached anthropic's api",
  'connecting from a restricted region',
  'country, region, or territory not supported',
  'unsupported_country_region_territory',
];
/** Claude Code's `API Error: 403 …`, and Codex's `unexpected status 403 Forbidden`. */
const FORBIDDEN = /(?:api error:|\bstatus:?) 403\b/i;
/** As Codex says it of a service whose `env_key` names a variable nobody set. */
const MISSING_VARIABLE = /missing environment variable: `([^`]+)`/i;
const CREDIT = ['credit balance is too low', 'credit balance too low', 'out of usage credits'];
/** Only words that name the certificate: any other trouble with the connection may pass. */
const CERTIFICATE = ['ssl certificate', 'self-signed certificate', 'ssl error (cert_'];
const NETWORK = [
  'request timed out',
  'connection error',
  'connection refused',
  'connection lost',
  'connection closed',
  'connection dropped',
  'unable to connect to api',
  'reach the api server',
  'no internet route',
  'connect through your proxy',
  'response stalled',
  'response stopped arriving',
  'response never arrived',
  'response stream was malformed',
  'error mid-response',
  'went to sleep',
];

/** The status of `API Error: 529 …`, else 0. */
function statusOf(detail: string): number {
  const at = detail.indexOf(API_ERROR);
  const status = at < 0 ? null : /^\d{3}\b/.exec(detail.slice(at + API_ERROR.length));
  return status ? Number(status[0]) : 0;
}

/** Only words that say nothing more can be compacted mean that the conversation is at its end. */
function lengthKind(words: string): TurnErrorKind {
  if (words.includes('cannot be compacted')) return 'messageTooLong';
  return words.includes('compacted as far as it can go') ? 'tooLong' : 'overLength';
}

const plain = (detail: string) => detail.toLowerCase().replaceAll('’', "'");

/**
 * What a failed turn's words say; null for words this app does not know. `hasOwnKey`: the
 * conversation works with a key or a service the person set, which may refuse with a 403 too.
 */
export function turnErrorKind(
  { detail, limit }: Pick<Notice, 'detail' | 'limit'>,
  said?: SaidProvider,
  hasOwnKey = false,
): TurnErrorKind | null {
  if (limit && isWindow(limit, said)) return 'limit';
  const words = plain(detail);
  const status = statusOf(detail);
  if (missingVariable(detail)) return 'missingVariable';
  if (has(words, REGION)) return 'region';
  if (status === 401 || has(words, SIGN_IN)) return 'signIn';
  if (hasOwnKey && isForbidden(detail)) return 'signIn';
  if (has(words, CREDIT)) return 'credit';
  if (words.startsWith('prompt is too long')) return lengthKind(words);
  if (status === 529 || words.includes('overloaded')) return 'overloaded';
  if (status === 429 || words.includes('not your usage limit')) return 'busy';
  if (status >= 500 || words.includes('internal server error')) return 'server';
  if (has(words, CERTIFICATE)) return 'certificate';
  if (has(words, NETWORK)) return 'network';
  return null;
}

/** Nothing was wrong with what was asked: the same turn may well go on now. */
export function passes(kind: TurnErrorKind): boolean {
  return kind === 'overloaded' || kind === 'server' || kind === 'busy' || kind === 'network';
}

/** A key or token set by hand comes before any sign-in: signing in again would change nothing. */
export function isKeyRefused(detail: string): boolean {
  return /fix external (api key|auth token)/i.test(detail);
}

/**
 * What was turned down where the conversation works with `key` by now: that, or the sign-in of an
 * account from before it. `either` where the words are said of both.
 */
export function turnedDown(detail: string, key: KeyInUse): 'signIn' | 'key' | 'either' {
  const words = plain(detail);
  if (has(words, SIGN_IN_ENDED[key])) return 'signIn';
  return has(words, EITHER[key] ?? []) ? 'either' : 'key';
}

/** The service refused the request: for the key, or for a balance or a permission it lacks. */
export function isForbidden(detail: string): boolean {
  return FORBIDDEN.test(detail);
}

/** The variable a key was to come from; null where the words are about something else. */
export function missingVariable(detail: string): string | null {
  return MISSING_VARIABLE.exec(detail)?.[1] ?? null;
}
