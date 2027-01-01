import { describe, expect, it } from 'vitest';
import {
  isForbidden,
  isKeyRefused,
  missingVariable,
  passes,
  turnErrorKind,
  turnedDown,
} from './turnErrors';

const kindOf = (detail: string) => turnErrorKind({ detail });

// As Claude Code 2.1.356 worded them.
const SAID = {
  overloaded: [
    'API Error: 529 Overloaded. This is a server-side issue, usually temporary — try again in a moment. If it persists, check your inference gateway (https://gateway.example.com).',
    'Repeated 529 Overloaded errors',
    // Antigravity's, as its engine hands them on (`agy/failure.rs`): by either status.
    'Overloaded · Our servers are experiencing high traffic right now, please try again in a minute. (agent executor error: generating and executing: Error 503, Message: No capacity available for model gemini-4-neon-high on the server, Status: UNAVAILABLE, Details: [map[@type:type.googleapis.com/google.rpc.ErrorInfo domain:cloudcode-pa.googleapis.com metadata:map[model:gemini-4-neon-high] reason:MODEL_CAPACITY_EXHAUSTED]])',
    'Overloaded · Our servers are experiencing high traffic right now, please try again in a minute. (agent executor error: generating and executing: Error 429, Message: No capacity available for model gemini-4-neon-high on the server, Status: RESOURCE_EXHAUSTED, Details: [map[@type:type.googleapis.com/google.rpc.ErrorInfo domain:cloudcode-pa.googleapis.com metadata:map[model:gemini-4-neon-high] reason:MODEL_CAPACITY_EXHAUSTED]])',
  ],
  server: [
    'API Error: 500 Internal server error. This is a server-side issue, usually temporary — try again in a moment.',
    'API Error: 503 Service unavailable',
  ],
  busy: [
    'API Error: Server is temporarily limiting requests (not your usage limit) · Number of request tokens has exceeded your per-minute rate limit',
    'API Error: 429 Too many requests',
  ],
  network: [
    'Request timed out',
    'API Error: Connection error.',
    'Unable to connect to API. Check your internet connection',
    'Can’t reach the API server — check your internet or DNS',
    'API Error: Server error mid-response. The response above may be incomplete.',
    'API Error: The response stopped arriving. The response above may be incomplete.',
    'API Error: Connection lost before a response was produced. Try again.',
    'API Error: Unable to connect to API (EPROTO)',
    'API Error: Connection dropped (ECONNRESET). A VPN, firewall, or security software can cause this. Check those or switch networks, then try again.',
    // Antigravity's.
    'Connection lost · There was a network issue connecting to the server, please try again.',
    'Connection lost · The request timed out waiting for a response from the server. Please try again.',
  ],
  // As 2.1.357 ended a turn where the server showed such a certificate.
  certificate: [
    "API Error: Unable to connect to API: Self-signed certificate detected (SELF_SIGNED_CERT_IN_CHAIN). The certificate comes from an authority Claude Code doesn't trust, usually a TLS-inspecting corporate proxy or a gateway signed by a private CA: set NODE_EXTRA_CA_CERTS to that CA bundle, or add it to the system certificate store · see https://code.claude.com/docs/en/network-config",
    "API Error: Unable to connect to API: Self-signed certificate detected (DEPTH_ZERO_SELF_SIGNED_CERT). The certificate comes from an authority Claude Code doesn't trust",
    "API Error: Unable to connect to API: SSL certificate verification failed (UNABLE_TO_VERIFY_LEAF_SIGNATURE). The certificates the server sent don't lead to a trusted authority.",
    'API Error: Unable to connect to API: SSL certificate has expired',
    'API Error: Unable to connect to API: SSL certificate is not yet valid',
    'API Error: Unable to connect to API: SSL certificate hostname mismatch',
    // Antigravity's.
    'SSL certificate error · Unable to establish a secure connection due to a TLS certificate error. Check your network proxy or system certificate settings.',
  ],
  signIn: [
    'Please run /login · API Error: 401 OAuth token has expired. Please obtain a new token or refresh your existing token.',
    'Not logged in · Please run /login',
    'Invalid API key · Fix external API key',
  ],
  // As Claude Code, Codex and OpenAI word it.
  region: [
    "API Error: Request blocked before it reached Anthropic's API (HTTP 403)",
    'Access blocked by Cloudflare. This usually happens when connecting from a restricted region (status 403 Forbidden), cf-ray: made-up-ray',
    'unexpected status 403 Forbidden: Country, region, or territory not supported',
    'API Error: 403 {"error":{"code":"unsupported_country_region_territory"}}',
  ],
  // As Codex ends a turn with a service whose `env_key` nobody set.
  missingVariable: ['Missing environment variable: `RELAY_KEY`.'],
  credit: ['Credit balance is too low', "You're out of usage credits. /model to switch models."],
  overLength: [
    'Prompt is too long',
    'Prompt is too long · automatic compaction failed: API Error: 500 Internal server error',
    'Prompt is too long · compacted, but not by enough',
  ],
  messageTooLong: [
    'Prompt is too long · the request is ~250000 tokens (limit 200000) but this conversation is only ~3229 tokens — the rest is system prompt, tool definitions, and attachment content. A single-exchange conversation cannot be compacted; reduce attached files/tools or start with less context.',
    'Prompt is too long · this conversation is a single exchange and cannot be compacted — the request size comes mostly from system prompt, tool definitions, or attachments.',
  ],
  tooLong: [
    'Prompt is too long · compacted as far as it can go, but the request is still about 250k tokens, over the 200k context limit',
  ],
} as const;

describe('what a failed turn’s words say', () => {
  it.each(Object.entries(SAID))('tells %s', (kind, words) => {
    for (const each of words) expect(kindOf(each), each).toBe(kind);
  });

  it('leaves words it does not know as they are', () => {
    for (const each of [
      '',
      'API Error: 400 due to tool use concurrency issues.',
      'API Error: 404 model: not-a-model',
      'The hook stopped this turn',
    ]) {
      expect(kindOf(each), each).toBeNull();
    }
  });

  it('takes a used-up limit from the daemon alone, never from the words', () => {
    const detail = "You've hit your 5-hour limit · resets 11am (Asia/Taipei)";
    expect(kindOf(detail)).toBeNull();
    const limit = { window: 'five_hour', resetsAt: null };
    expect(turnErrorKind({ detail, limit })).toBe('limit');
  });

  it('takes one of Codex’s that is no window by its words, as any other', () => {
    const limit = { window: null, resetsAt: null };
    const kindOfCodex = (detail: string) => turnErrorKind({ detail, limit }, 'codex');
    expect(kindOfCodex('Your workspace is out of credits. Add credits to continue.')).toBeNull();
    expect(kindOfCodex('API Error: 429 · Slow down')).toBe('busy');
    expect(turnErrorKind({ detail: '', limit })).toBe('limit');
  });

  it('knows which trouble passes by itself', () => {
    expect((['overloaded', 'server', 'busy', 'network'] as const).every(passes)).toBe(true);
    const stays = [
      'certificate',
      'region',
      'signIn',
      'missingVariable',
      'credit',
      'overLength',
      'messageTooLong',
      'tooLong',
      'limit',
    ] as const;
    expect(stays.some(passes)).toBe(false);
  });

  it('tells a refused key, which signing in does not mend, from a sign-in that ended', () => {
    expect(isKeyRefused('Invalid API key · Fix external API key')).toBe(true);
    expect(isKeyRefused('Login expired · Please run /login')).toBe(false);
  });

  it.each([
    'API Error: 403 {"error":{"message":"made up"}}',
    'unexpected status 403 Forbidden: made up, url: http://127.0.0.1:8123/v1/responses',
  ])('takes a refusal for the key’s only where the person set one: %s', (detail) => {
    expect(turnErrorKind({ detail }, 'codex', true)).toBe('signIn');
    expect(turnErrorKind({ detail }, 'codex')).toBeNull();
    expect(isForbidden(detail)).toBe(true);
    expect(isForbidden(detail.replace('403', '401'))).toBe(false);
  });

  it('takes a region that is turned away for no key’s fault, nor a sign-in’s', () => {
    for (const each of SAID.region) {
      expect(turnErrorKind({ detail: each }, 'claude', true), each).toBe('region');
      expect(turnErrorKind({ detail: `Please run /login · ${each}` }), each).toBe('region');
    }
  });

  const LOGIN_ENDED = [
    'Login expired · Please run /login',
    'Login reached its time limit · Please run /login',
    'Failed to authenticate: OAuth session expired and could not be refreshed',
  ];
  // As Claude Code words a gateway's `401 invalid x-api-key` too, with ANTHROPIC_AUTH_TOKEN set.
  const NOT_LOGGED_IN = 'Not logged in · Please run /login';
  const TOKEN_ENDED = [
    'Please run /login · API Error: 401 {"error":{"message":"OAuth token has expired. Please obtain a new token or refresh your existing token."}}',
    'OAuth token revoked · Please run /login',
    'Please run /login · API Error: 401 OAuth token has been revoked.',
  ];
  const KEY_REFUSED = [
    'Please run /login · API Error: 401 {"error":{"message":"made up"}}',
    'Please run /login · API Error: 401 {"error":{"message":"Expired. Please sign in again."}}',
    'Invalid API key · Fix external API key',
  ];

  it.each([
    ['api', [NOT_LOGGED_IN, ...TOKEN_ENDED], KEY_REFUSED],
    // Which of the two OAuth tokens expired, nobody can tell: the one in use is looked at first.
    ['token', [NOT_LOGGED_IN], [...TOKEN_ENDED, ...KEY_REFUSED]],
  ] as const)(
    'tells a sign-in that ended from what is there since, and what may be either: %s',
    (key, either, refused) => {
      for (const each of LOGIN_ENDED) expect(turnedDown(each, key), each).toBe('signIn');
      for (const each of either) expect(turnedDown(each, key), each).toBe('either');
      for (const each of refused) expect(turnedDown(each, key), each).toBe('key');
    },
  );

  it.each(['service', 'signedInKey'] as const)(
    'takes only Codex’s own words for its sign-in’s end, not those of who it asked: %s',
    (key) => {
      for (const why of ['refresh token has expired', 'refresh token was already used']) {
        const ended = `API Error: 401 · Your access token could not be refreshed because your ${why}. Please log out and sign in again.`;
        expect(turnedDown(ended, key), ended).toBe('signIn');
      }
      for (const answered of [
        'unexpected status 401 Unauthorized: not logged in',
        'API Error: 401 · unexpected status 401 Unauthorized: Token expired, please sign in again',
      ]) {
        expect(turnedDown(answered, key), answered).toBe('key');
      }
    },
  );

  it('names the variable that is not there', () => {
    expect(missingVariable('Missing environment variable: `RELAY_KEY`.')).toBe('RELAY_KEY');
    expect(missingVariable('Not logged in · Please run /login')).toBeNull();
  });
});
