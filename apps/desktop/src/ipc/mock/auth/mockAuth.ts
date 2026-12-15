import { currentLanguage, serverLanguage } from '@/i18n';
import { apiError } from '../../errors';
import type { Methods } from '../../methods';
import type { ApiError, AuthPurpose, AuthStatus, SendAuthCode } from '../../types';
import type { Lifecycle } from '../lifecycle';
import type { MockRuntime } from '../runtime';
import {
  type MockAuthState,
  type MockUser,
  SAMPLE_AVATAR,
  sampleAnnouncements,
  samplePasskeys,
} from './session';
import { type MockMembership, MockWebSignIn } from './webSignIn';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

const SECOND = 1000;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
/** Every code the mock "mails" is this one. */
export const MOCK_EMAIL_CODE = '123456';
const CODE_LIFETIME = 10 * MINUTE;
const RESEND_AFTER = 60 * SECOND;
const MAX_CODE_ATTEMPTS = 5;
const MAX_AVATAR_BYTES = 5 * 1024 * 1024;
const AVATAR_TYPES = new Set(['image/png', 'image/jpeg', 'image/webp']);
const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

/** Methods that need someone signed in; the daemon refuses them otherwise. */
const NEEDS_SIGN_IN = new Set<string>([
  'instance.create',
  'instance.start',
  'instance.restart',
  'developer.application',
  'developer.apply',
  'developer.keys',
  'developer.createKey',
  'developer.revokeKey',
  'developer.profile',
  'developer.updateProfile',
  'developer.setAvatar',
  'developer.removeAvatar',
]);

interface SentCode {
  purpose: AuthPurpose;
  sentAt: number;
  attempts: number;
}

export type MockAuthScenario =
  | 'signedOut'
  | 'signedIn'
  | 'signedOutOffline'
  /** The server ended the sign-in on its own: a refresh token came back too late. */
  | 'endedByServer'
  | 'offline'
  | 'online'
  | 'avatar'
  | 'announcements'
  | 'turnstileInteractive'
  | 'turnstileFails'
  | 'turnstileOff'
  /** The server knows nothing of signing in in the browser or passkeys, as before them. */
  | 'webSignInUnknown'
  /** The browser never comes back from a sign-in. */
  | 'webSignInWaits'
  /** The person cancels at GitHub, Google or the passkey prompt. */
  | 'webSignInDenied'
  /** A sign-in that waits ends as if ten minutes went by. */
  | 'webSignInTimedOut'
  /** Zoe has no passkeys, or her two back. */
  | 'passkeysEmpty';

/**
 * The membership server and the daemon's `auth` subsystem in one: signing in and registering by
 * email code or in the browser, the profile, passkeys, and announcements. Signed in, everything
 * works without the server.
 */
export class MockAuth implements MockMembership {
  private codes = new Map<string, SentCode>();
  private usedTokens = new Set<string>();
  private readonly web: MockWebSignIn;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly lifecycle: Lifecycle,
    readonly state: MockAuthState,
  ) {
    this.web = new MockWebSignIn(runtime, this);
  }

  // ── What the daemon reports ──

  private user(): MockUser | undefined {
    return this.state.users.find((user) => user.id === this.state.session);
  }

  isSignedIn(): boolean {
    return this.user() !== undefined;
  }

  private serverOrigin(): string {
    return typeof window === 'undefined' ? 'http://127.0.0.1:58080' : window.location.origin;
  }

  status(): AuthStatus {
    const origin = this.serverOrigin();
    const turnstile = new URL('/src/ipc/mock/auth/turnstile.html', origin);
    if (this.state.turnstile !== 'auto') turnstile.searchParams.set('mode', this.state.turnstile);
    const language = serverLanguage(currentLanguage());
    const base = {
      server: { url: origin, turnstileUrl: turnstile.toString() },
      announcements: this.state.announcements.map((announcement) => ({
        id: announcement.id,
        level: announcement.level,
        title: announcement.title[language],
        body: announcement.body[language],
        ...(announcement.startsAt ? { startsAt: announcement.startsAt } : {}),
        ...(announcement.endsAt ? { endsAt: announcement.endsAt } : {}),
      })),
      ...(this.state.offlineSince !== null
        ? { offlineSince: new Date(this.state.offlineSince).toISOString() }
        : {}),
    };
    const user = this.user();
    if (!user) {
      const { webSignIn, ended } = this.state;
      return {
        state: 'signedOut',
        ...base,
        ...(webSignIn ? { webSignIn: { ...webSignIn } } : {}),
        ...(ended ? { ended: { ...ended } } : {}),
      };
    }
    return {
      state: 'signedIn',
      user: {
        id: user.id,
        email: user.email,
        username: user.username,
        ...(user.avatar ? { avatar: user.avatar } : {}),
      },
      ...base,
    };
  }

  /** Tells every client. */
  changed(): void {
    this.runtime.emit({ event: 'auth.changed', data: this.status() });
  }

  // ── What the daemon refuses ──

  /** Why an account can't start now, or null when it can. */
  startRefusal(): ApiError | null {
    return this.user() ? null : apiError('auth_required', 'sign in first');
  }

  /** Throws what the daemon answers for a method that needs someone signed in. */
  guard(method: string): void {
    if (NEEDS_SIGN_IN.has(method) && !this.user()) {
      this.runtime.fail('auth_required', 'sign in first');
    }
  }

  // ── Server calls ──

  reachServer(): void {
    if (this.state.offlineSince !== null) {
      this.runtime.fail('server_unreachable', 'the server could not be reached');
    }
  }

  private findUser(email: string): MockUser | undefined {
    const wanted = email.trim().toLowerCase();
    return this.state.users.find((user) => user.email.toLowerCase() === wanted);
  }

  private checkEmail(email: string): string {
    const trimmed = email.trim();
    if (!EMAIL.test(trimmed) || trimmed.length > 254) {
      this.runtime.fail('invalid_request', 'invalid email address', { field: 'email' });
    }
    return trimmed.toLowerCase();
  }

  private checkCode(email: string, purpose: AuthPurpose, code: string): void {
    const sent = this.codes.get(email);
    if (!sent || sent.purpose !== purpose) {
      this.runtime.fail('email_code_invalid', 'no code was sent to this address');
    }
    if (this.runtime.now() - sent.sentAt > CODE_LIFETIME || sent.attempts >= MAX_CODE_ATTEMPTS) {
      this.runtime.fail('email_code_expired', 'the code has expired');
    }
    if (code.trim() !== MOCK_EMAIL_CODE) {
      sent.attempts += 1;
      this.runtime.fail('email_code_invalid', 'the code is wrong');
    }
  }

  signIn(user: MockUser): AuthStatus {
    this.state.session = user.id;
    this.state.ended = null;
    this.web.reset();
    this.codes.delete(user.email);
    this.changed();
    return this.status();
  }

  private sendCode = async ({ email, purpose, turnstileToken }: SendAuthCode) => {
    this.reachServer();
    const address = this.checkEmail(email);
    if (this.state.requiresTurnstile) {
      if (!turnstileToken || turnstileToken === 'fail' || this.usedTokens.has(turnstileToken)) {
        this.runtime.fail('turnstile_failed', 'the Turnstile token was not accepted');
      }
      this.usedTokens.add(turnstileToken);
    }
    const user = this.findUser(address);
    if (purpose === 'register' && user) this.runtime.fail('email_taken', 'already registered');
    if (purpose === 'login' && !user) this.runtime.fail('email_not_registered', 'not registered');
    if (user?.banned) this.runtime.fail('user_banned', 'the user is banned');
    const previous = this.codes.get(address);
    const since = previous ? this.runtime.now() - previous.sentAt : Number.POSITIVE_INFINITY;
    if (since < RESEND_AFTER) {
      this.runtime.fail('rate_limited', 'a code was sent moments ago', {
        retryAfter: String(Math.ceil((RESEND_AFTER - since) / SECOND)),
      });
    }
    await this.runtime.sleep(this.runtime.options.latency > 0 ? 500 : 0);
    this.codes.set(address, { purpose, sentAt: this.runtime.now(), attempts: 0 });
    return null;
  };

  private register: Handler<'auth.register'> = async ({ email, code }) => {
    this.reachServer();
    const address = this.checkEmail(email);
    if (this.findUser(address)) this.runtime.fail('email_taken', 'already registered');
    this.checkCode(address, 'register', code);
    const user: MockUser = {
      id: crypto.randomUUID(),
      email: address,
      username: address.split('@')[0] ?? address,
      avatar: null,
      banned: false,
      passkeys: [],
      identities: [],
    };
    this.state.users.push(user);
    return this.signIn(user);
  };

  private login: Handler<'auth.login'> = async ({ email, code }) => {
    this.reachServer();
    const address = this.checkEmail(email);
    const user = this.findUser(address);
    if (!user) this.runtime.fail('email_not_registered', 'not registered');
    if (user.banned) this.runtime.fail('user_banned', 'the user is banned');
    this.checkCode(address, 'login', code);
    return this.signIn(user);
  };

  private logout: Handler<'auth.logout'> = async () => {
    this.state.session = null;
    this.state.ended = null;
    await Promise.all(
      this.runtime.state.instances.map((entry) => this.lifecycle.stop(entry, true)),
    );
    this.changed();
    return this.status();
  };

  signedInUser(): MockUser {
    const user = this.user();
    if (!user) return this.runtime.fail('auth_required', 'sign in first');
    return user;
  }

  private updateProfile: Handler<'profile.update'> = ({ username }) => {
    this.reachServer();
    const user = this.signedInUser();
    const name = username.trim();
    if ([...name].length < 1 || [...name].length > 32 || /\p{Cc}/u.test(name)) {
      this.runtime.fail('invalid_request', 'invalid username', { field: 'username' });
    }
    user.username = name;
    this.changed();
    return this.status();
  };

  private setAvatar: Handler<'profile.setAvatar'> = async ({ image, mime }) => {
    this.reachServer();
    const user = this.signedInUser();
    const bytes = Math.floor((image.length * 3) / 4);
    if (!AVATAR_TYPES.has(mime) || bytes === 0 || bytes > MAX_AVATAR_BYTES) {
      this.runtime.fail('avatar_invalid', 'the picture cannot be used');
    }
    await this.runtime.sleep(this.runtime.options.latency > 0 ? 400 : 0);
    user.avatar = `data:${mime};base64,${image}`;
    this.changed();
    return this.status();
  };

  private removeAvatar: Handler<'profile.removeAvatar'> = () => {
    this.reachServer();
    this.signedInUser().avatar = null;
    this.changed();
    return this.status();
  };

  handlers(): { [M in keyof Methods]?: Handler<M> } {
    return {
      'auth.status': () => this.status(),
      // Unreachable, the daemon can't ask, so it keeps the check and offers nothing else.
      'auth.signInOptions': () => ({
        turnstile: this.state.offlineSince !== null || this.state.requiresTurnstile,
        methods: this.web.methods(),
      }),
      'auth.sendCode': this.sendCode,
      'auth.register': this.register,
      'auth.login': this.login,
      'auth.logout': this.logout,
      'profile.update': this.updateProfile,
      'profile.setAvatar': this.setAvatar,
      'profile.removeAvatar': this.removeAvatar,
      ...this.web.handlers(),
    };
  }

  // ── Development scenarios ──

  scenario(name: MockAuthScenario): void {
    const { state } = this;
    const now = this.runtime.now();
    const user = state.users[0];
    if (!user) return;
    switch (name) {
      case 'signedOut':
        state.session = null;
        state.offlineSince = null;
        this.web.reset();
        break;
      case 'signedOutOffline':
        state.session = null;
        state.offlineSince = now - 5 * MINUTE;
        break;
      case 'endedByServer':
        state.session = null;
        state.offlineSince = null;
        state.ended = { reason: 'refreshReuse', phones: 2 };
        this.web.reset();
        break;
      case 'signedIn':
        state.session = user.id;
        state.offlineSince = null;
        this.web.reset();
        break;
      case 'offline':
        state.session = user.id;
        state.offlineSince = now - 26 * HOUR;
        break;
      case 'online':
        state.offlineSince = null;
        break;
      case 'avatar':
        user.avatar = user.avatar ? null : SAMPLE_AVATAR;
        break;
      case 'announcements':
        state.announcements = state.announcements.length > 0 ? [] : sampleAnnouncements(now);
        break;
      case 'turnstileInteractive':
        state.turnstile = state.turnstile === 'interactive' ? 'auto' : 'interactive';
        break;
      case 'turnstileFails':
        state.turnstile = state.turnstile === 'fail' ? 'auto' : 'fail';
        break;
      case 'turnstileOff':
        state.requiresTurnstile = !state.requiresTurnstile;
        break;
      case 'webSignInUnknown':
        state.hasWebSignIn = !state.hasWebSignIn;
        break;
      case 'webSignInWaits':
        state.webOutcome = state.webOutcome === 'waits' ? 'success' : 'waits';
        break;
      case 'webSignInDenied':
        state.webOutcome = state.webOutcome === 'access_denied' ? 'success' : 'access_denied';
        break;
      case 'webSignInTimedOut':
        this.web.timeOut();
        break;
      case 'passkeysEmpty':
        user.passkeys = user.passkeys.length > 0 ? [] : samplePasskeys(now);
        break;
    }
    if (state.session === null) {
      for (const entry of this.runtime.state.instances) void this.lifecycle.stop(entry, true);
    }
    this.changed();
  }
}
