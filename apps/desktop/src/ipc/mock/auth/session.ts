import type {
  AnnouncementLevel,
  LinkedIdentity,
  Passkey,
  SignInEnded,
  SignInMethods,
  WebSignIn,
  WebSignInProblem,
} from '../../types';

const DAY = 24 * 60 * 60_000;

export interface MockUser {
  id: string;
  email: string;
  username: string;
  /** A `data:` URL, as the daemon caches it. */
  avatar: string | null;
  banned: boolean;
  passkeys: Passkey[];
  identities: LinkedIdentity[];
}

/** How the mock browser comes back from a sign-in: signed in, never, or with a problem. */
export type MockWebOutcome = 'success' | 'waits' | WebSignInProblem;

/** What the server would hold, plus the one session this computer has. */
export interface MockAuthState {
  users: MockUser[];
  /** The signed-in user's id; null when signed out. */
  session: string | null;
  /** Since when the server can't be reached; signed in, the app goes on without it. */
  offlineSince: number | null;
  announcements: MockAnnouncement[];
  /** How the mock Turnstile page behaves. */
  turnstile: 'auto' | 'interactive' | 'fail';
  /** The server's switch: whether sending a code needs a Turnstile token. */
  requiresTurnstile: boolean;
  /** Whether the server knows signing in in the browser and passkeys at all; older ones don't. */
  hasWebSignIn: boolean;
  /** The ways of signing in in the browser the server offers, when it knows them. */
  methods: SignInMethods;
  /** A sign-in in the browser that waits or failed, while signed out. */
  webSignIn: WebSignIn | null;
  webOutcome: MockWebOutcome;
  /** Why the server ended the last sign-in, until the next one. */
  ended: SignInEnded | null;
}

/** An announcement in both interface languages; the server picks one by Accept-Language. */
export interface MockAnnouncement {
  id: string;
  level: AnnouncementLevel;
  title: { 'zh-TW': string; en: string };
  body: { 'zh-TW': string; en: string };
  startsAt?: string;
  endsAt?: string;
}

export const MOCK_USER_ID = '0192f7a0-0005-7000-8000-000000000001';

/**
 * Signed in as Zoe, with no avatar, two passkeys and her GitHub account; banned@example.com
 * can't sign in. The server offers every way of signing in in the browser.
 */
export function createAuthState(now = Date.now()): MockAuthState {
  return {
    users: [
      {
        id: MOCK_USER_ID,
        email: 'zoe@example.com',
        username: 'Zoe',
        avatar: null,
        banned: false,
        passkeys: samplePasskeys(now),
        identities: [
          {
            provider: 'github',
            email: 'zoe@example.com',
            createdAt: new Date(now - 64 * DAY).toISOString(),
          },
        ],
      },
      {
        id: '0192f7a0-0005-7000-8000-000000000002',
        email: 'banned@example.com',
        username: 'Banned',
        avatar: null,
        banned: true,
        passkeys: [],
        identities: [],
      },
    ],
    session: MOCK_USER_ID,
    offlineSince: null,
    announcements: [],
    turnstile: 'auto',
    requiresTurnstile: true,
    hasWebSignIn: true,
    methods: { github: true, google: true, passkey: true },
    webSignIn: null,
    webOutcome: 'success',
    ended: null,
  };
}

/** Named as the server names them, after the password manager that keeps them. */
export function samplePasskeys(now = Date.now()): Passkey[] {
  return [
    {
      id: 'pk-icloud-keychain',
      name: 'iCloud Keychain',
      createdAt: new Date(now - 41 * DAY).toISOString(),
      lastUsedAt: new Date(now - 2 * DAY).toISOString(),
    },
    {
      id: 'pk-1password',
      name: '1Password',
      createdAt: new Date(now - 12 * DAY).toISOString(),
    },
  ];
}

/** A friendly round picture, for trying the profile with an avatar. */
export const SAMPLE_AVATAR = `data:image/svg+xml;base64,${btoa(
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">' +
    '<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">' +
    '<stop offset="0" stop-color="#7cc4ff"/><stop offset="1" stop-color="#8a55d6"/>' +
    '</linearGradient></defs><rect width="64" height="64" fill="url(#g)"/>' +
    '<circle cx="32" cy="26" r="11" fill="#fff" fill-opacity=".9"/>' +
    '<path d="M12 60c2-12 10-18 20-18s18 6 20 18" fill="#fff" fill-opacity=".9"/></svg>',
)}`;

export function sampleAnnouncements(now = Date.now()): MockAnnouncement[] {
  return [
    {
      id: 'maintenance-2026-10',
      level: 'info',
      title: { 'zh-TW': '伺服器維護', en: 'Server maintenance' },
      body: {
        'zh-TW': '10 月 25 日 02:00–03:00 暫停登入與註冊，執行中的帳號不受影響。',
        en: 'Signing in and registering pause on October 25, 02:00–03:00. Running accounts are not affected.',
      },
      startsAt: new Date(now - DAY).toISOString(),
      endsAt: new Date(now + 4 * DAY).toISOString(),
    },
    {
      id: 'phone-app-2026-11',
      level: 'warning',
      title: { 'zh-TW': '手機 App 更新', en: 'Phone app update' },
      body: {
        'zh-TW': '11 月 1 日起，手機遙控需要手機 App 1.2 版以上。',
        en: 'From November 1, phone remote needs version 1.2 or later of the phone app.',
      },
    },
  ];
}
