import type { Methods } from '../../methods';
import type { AuthStatus, Passkey, SignInMethods, WebSignInMethod } from '../../types';
import type { MockRuntime } from '../runtime';
import type { MockAuthState, MockUser } from './session';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

/** What signing in in the browser needs of the rest of the membership mock. */
export interface MockMembership {
  readonly state: MockAuthState;
  status(): AuthStatus;
  changed(): void;
  /** Throws `server_unreachable` while the server can't be reached. */
  reachServer(): void;
  isSignedIn(): boolean;
  /** Throws `auth_required` while nobody is signed in. */
  signedInUser(): MockUser;
  /** Signs `user` in and tells every client. */
  signIn(user: MockUser): void;
}

const NO_METHODS: SignInMethods = { github: false, google: false, passkey: false };

/** Names the server gives new passkeys, after the password manager that keeps them. */
const NEW_PASSKEY_NAMES = ['Google Password Manager', 'Windows Hello', 'Chrome on Mac'];

/**
 * Signing in with GitHub, Google or a passkey in the system browser, and the passkeys and
 * linked accounts of whoever is signed in. The mock browser comes back on its own after a short
 * while (a moment in tests), signed in as the first user unless a scenario says otherwise.
 */
export class MockWebSignIn {
  private stopWaiting: (() => void) | null = null;
  private added = 0;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly membership: MockMembership,
  ) {}

  /** What `auth.signInOptions` says; nothing without the server, which the daemon can't ask. */
  methods(): SignInMethods {
    const { state } = this.membership;
    if (state.offlineSince !== null || !state.hasWebSignIn) return { ...NO_METHODS };
    return { ...state.methods };
  }

  /** Forgets a sign-in that waits or failed, without telling anyone. */
  reset(): void {
    this.stopWaiting?.();
    this.stopWaiting = null;
    this.membership.state.webSignIn = null;
  }

  /** A waiting sign-in ends as if the browser never came back within ten minutes. */
  timeOut(): void {
    const { state } = this.membership;
    if (state.webSignIn?.state !== 'waiting') return;
    this.stopWaiting?.();
    this.stopWaiting = null;
    state.webSignIn = { method: state.webSignIn.method, state: 'failed', problem: 'timed_out' };
  }

  private browserDelay(): number {
    return this.runtime.options.latency > 0 ? 2600 : 20;
  }

  /** The stand-in for the server's page, served by Vite next to this file. */
  private page(params: Record<string, string>): string {
    const origin =
      typeof window === 'undefined' ? 'http://127.0.0.1:58080' : window.location.origin;
    const url = new URL('/src/ipc/mock/auth/browser.html', origin);
    for (const [name, value] of Object.entries(params)) url.searchParams.set(name, value);
    return url.toString();
  }

  private start: Handler<'auth.startWebSignIn'> = ({ method }) => {
    const { state } = this.membership;
    if (this.membership.isSignedIn()) {
      this.runtime.fail('invalid_request', 'someone is signed in already');
    }
    if (!this.methods()[method]) {
      this.runtime.fail('invalid_request', 'the server does not offer this way of signing in');
    }
    this.reset();
    state.webSignIn = { method, state: 'waiting' };
    this.membership.changed();
    if (state.webOutcome !== 'waits') {
      this.stopWaiting = this.runtime.schedule(this.browserDelay(), () => this.comeBack(method));
    }
    return { url: this.page({ method }) };
  };

  /** The browser comes back to the daemon, which finishes signing in or says why it can't. */
  private comeBack(method: WebSignInMethod): void {
    this.stopWaiting = null;
    const { state } = this.membership;
    if (state.webSignIn?.state !== 'waiting' || state.webSignIn.method !== method) return;
    const outcome = state.offlineSince !== null ? 'server_unreachable' : state.webOutcome;
    if (outcome !== 'success' && outcome !== 'waits') {
      state.webSignIn = { method, state: 'failed', problem: outcome };
      this.membership.changed();
      return;
    }
    const [user] = state.users;
    if (!user) return;
    const now = this.runtime.timestamp();
    if (method === 'passkey') {
      const [first] = user.passkeys;
      if (first) first.lastUsedAt = now;
    } else if (!user.identities.some((identity) => identity.provider === method)) {
      user.identities.push({ provider: method, email: user.email, createdAt: now });
    }
    state.webSignIn = null;
    this.membership.signIn(user);
  }

  private cancel: Handler<'auth.cancelWebSignIn'> = () => {
    this.reset();
    this.membership.changed();
    return this.membership.status();
  };

  /** The signed-in user, on a server that knows passkeys; an older one has no such route. */
  private passkeyOwner(): MockUser {
    this.membership.reachServer();
    const user = this.membership.signedInUser();
    if (!this.membership.state.hasWebSignIn) this.runtime.fail('not_found', 'no such route');
    return user;
  }

  private passkeys: Handler<'auth.passkeys'> = () =>
    [...this.passkeyOwner().passkeys].sort(
      (a, b) => Date.parse(a.createdAt) - Date.parse(b.createdAt),
    );

  private removePasskey: Handler<'auth.removePasskey'> = ({ id }) => {
    const user = this.passkeyOwner();
    const index = user.passkeys.findIndex((passkey) => passkey.id === id);
    if (index < 0) this.runtime.fail('not_found', 'no such passkey');
    user.passkeys.splice(index, 1);
    return null;
  };

  /** The one-time page adds a passkey a little later, as if the person went through it. */
  private addPasskey: Handler<'auth.addPasskey'> = () => {
    const user = this.passkeyOwner();
    if (this.membership.state.webOutcome === 'success') {
      this.runtime.schedule(this.browserDelay() * 1.5, () => {
        if (!this.membership.isSignedIn() || this.membership.signedInUser() !== user) return;
        const name = NEW_PASSKEY_NAMES[this.added % NEW_PASSKEY_NAMES.length] ?? 'Passkey';
        this.added += 1;
        const passkey: Passkey = {
          id: `pk-new-${this.added}`,
          name,
          createdAt: this.runtime.timestamp(),
        };
        user.passkeys.push(passkey);
      });
    }
    return { url: this.page({ purpose: 'passkey' }) };
  };

  private identities: Handler<'auth.identities'> = () =>
    this.passkeyOwner().identities.map((identity) => ({ ...identity }));

  handlers(): { [M in keyof Methods]?: Handler<M> } {
    return {
      'auth.startWebSignIn': this.start,
      'auth.cancelWebSignIn': this.cancel,
      'auth.passkeys': this.passkeys,
      'auth.removePasskey': this.removePasskey,
      'auth.addPasskey': this.addPasskey,
      'auth.identities': this.identities,
    };
  }
}
