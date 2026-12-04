// The accounts' two sign-ins in the preview (docs/engines.md): how each stands, and authorizing
// Claude Code in the account's browser, step by step, with every way it can end.
import { enginesOf, needOf, resolveEngine } from '@/features/engines/engineModel';
import { apiError, DaemonError } from '../errors';
import type { Methods } from '../methods';
import type {
  ApiError,
  ClaudeEngine,
  ClaudeEngineState,
  ClaudeEngines,
  EngineAuthorization,
  EngineAuthorizationState,
  InstanceStatus,
} from '../types';
import { crewOf } from './crew';
import { noteEngines } from './crew/engines';
import type { MockInstance } from './fixtures';
import type { MockRuntime } from './runtime';

/** How an account's two sign-ins can stand. */
export const MOCK_ENGINE_CASES = [
  'cliOnly',
  'desktopOnly',
  'desktopReady',
  'both',
  'bothUnauthorized',
  'same',
  'changed',
  'cliEnded',
  'desktopEnded',
  'nobody',
] as const;
export type MockEngineCase = (typeof MOCK_ENGINE_CASES)[number];

/** How the next authorization goes: well, or one of the ways it does not. */
export const MOCK_AUTHORIZATION_ENDS = [
  'done',
  'codeRefused',
  'wrongAccount',
  'failed',
  'expired',
  'browserBlocked',
] as const;
export type MockAuthorizationEnd = (typeof MOCK_AUTHORIZATION_ENDS)[number];

const CLI_EMAIL = 'hello@example.net';
const DESKTOP_EMAIL = 'studio@example.com';
const OTHER_EMAIL = 'someone@example.org';
const PAGE =
  'https://claude.ai/oauth/authorize?code=true&client_id=mock&redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback&state=mock';
const MAX_CODE_CHARS = 512;

const OUT: ClaudeEngineState = { state: 'signed_out' };
const ready = (email: string): ClaudeEngineState => ({ state: 'ready', email });
const unauthorized = (email: string): ClaudeEngineState => ({
  state: 'needs_authorization',
  email,
});
const ended = (email: string): ClaudeEngineState => ({ state: 'ended', email });

/** What 自動 comes to: Claude Code's own sign-in, else whichever there is. */
function autoOf({ cli, desktop }: Pick<ClaudeEngines, 'cli' | 'desktop'>): ClaudeEngine | null {
  if (cli.state === 'ready') return 'cli';
  if (desktop.state !== 'signed_out') return 'desktop';
  return cli.state === 'signed_out' ? null : 'cli';
}

function made(cli: ClaudeEngineState, desktop: ClaudeEngineState): ClaudeEngines {
  const auto = autoOf({ cli, desktop });
  return { cli, desktop, ...(auto ? { auto } : {}) };
}

const CASES: Readonly<Record<MockEngineCase, ClaudeEngines>> = {
  cliOnly: made(ready(CLI_EMAIL), OUT),
  desktopOnly: made(OUT, unauthorized(DESKTOP_EMAIL)),
  desktopReady: made(OUT, ready(DESKTOP_EMAIL)),
  both: made(ready(CLI_EMAIL), ready(DESKTOP_EMAIL)),
  bothUnauthorized: made(ready(CLI_EMAIL), unauthorized(DESKTOP_EMAIL)),
  same: { ...made(ready(CLI_EMAIL), ready(CLI_EMAIL)), isOneSignIn: true },
  changed: made(OUT, { ...unauthorized(DESKTOP_EMAIL), authorizedAs: OTHER_EMAIL }),
  cliEnded: made(ended(CLI_EMAIL), OUT),
  desktopEnded: made(OUT, ended(DESKTOP_EMAIL)),
  nobody: made(OUT, OUT),
};

/** The account's status as `engines` make it. */
function statusOf(engines: ClaudeEngines): Partial<InstanceStatus> {
  const { cli, desktop } = engines;
  const isDesktops = cli.state === 'signed_out' && desktop.state !== 'signed_out';
  return {
    engines,
    signedInAs: cli.email ?? desktop.email ?? null,
    signedInFromDesktop: isDesktops || undefined,
    signInEnded: cli.state === 'ended' || undefined,
  };
}

function fromUrl<T extends string>(name: string, known: readonly T[]): T | null {
  if (!import.meta.env.DEV || typeof window === 'undefined') return null;
  const value = new URLSearchParams(window.location.search).get(name);
  return known.find((each) => each === value) ?? null;
}

const REFUSALS = {
  authorize: 'engine_not_authorized',
  ended: 'engine_sign_in_ended',
  signIn: 'engine_signed_out',
  nobody: 'engine_signed_out',
} as const;

export interface EnginesDeps {
  runtime: MockRuntime;
  /** Starts the account unless it runs; false when it did not come up. */
  startAccount(instance: string): Promise<boolean>;
}

export class MockEngines {
  private readonly runtime: MockRuntime;
  private next: MockAuthorizationEnd = 'done';

  constructor(private readonly deps: EnginesDeps) {
    this.runtime = deps.runtime;
    // `?engines=both` puts account 2 in a case from the start, `?engineAuth=wrongAccount` has
    // authorizations go that way.
    const first = fromUrl('engines', MOCK_ENGINE_CASES);
    const end = fromUrl('engineAuth', MOCK_AUTHORIZATION_ENDS);
    if (end) this.next = end;
    if (first) this.runtime.schedule(0, () => this.play(2, first));
  }

  handlers(): Partial<{
    [M in Extract<keyof Methods, `engine.${string}`>]: (
      params: Methods[M]['params'],
    ) => Methods[M]['result'] | Promise<Methods[M]['result']>;
  }> {
    return {
      'engine.authorize': ({ instance, engine, isSso }) => this.authorize(instance, engine, isSso),
      'engine.submitCode': ({ id, code }) => this.submit(id, code),
      'engine.openPage': ({ id }) => {
        const { instance } = this.find(id);
        return this.openBrowser(instance);
      },
      'engine.cancel': ({ id }) => {
        const found = this.runtime.state.authorizations.find((each) => each.id === id);
        if (found && !isOver(found.state)) this.move(found, { kind: 'cancelled' });
        return null;
      },
      'engine.refresh': ({ instance }) => enginesOf(this.runtime.findInstance(instance).status),
      'engine.signOut': ({ instance, engine }) => {
        const entry = this.runtime.findInstance(instance);
        const before = enginesOf(entry.status);
        const { email } = before[engine];
        const left = engine === 'cli' ? OUT : email ? unauthorized(email) : OUT;
        const next = made(
          engine === 'cli' ? left : before.cli,
          engine === 'desktop' ? left : before.desktop,
        );
        this.put(entry, next);
        return next;
      },
    };
  }

  /** The engine a conversation of the account starts with. */
  engineFor(instance: string, choice: ClaudeEngine | undefined): ClaudeEngine {
    const entry = this.runtime.findInstance(instance);
    return resolveEngine(enginesOf(entry.status), choice, entry.instance.engine);
  }

  /** Why nothing starts with that engine now; null when it can. */
  refusal(instance: string, choice: ClaudeEngine | undefined): ApiError | null {
    const entry = this.runtime.findInstance(instance);
    // A test that says nothing of sign-ins starts conversations in any account.
    if (!entry.status.engines && !this.runtime.options.live) return null;
    const engines = enginesOf(entry.status);
    const engine = resolveEngine(engines, choice, entry.instance.engine);
    const need = needOf(engines, engine);
    if (!need) return null;
    const { email } = engines[engine];
    return apiError(REFUSALS[need.kind], 'the engine cannot work yet', {
      engine,
      ...(email ? { email } : {}),
    });
  }

  // ── Controls for development and tests ──

  play(slot: number, which: MockEngineCase): void {
    const entry = this.runtime.state.instances.find((each) => each.instance.slot === slot);
    if (entry) this.put(entry, structuredClone(CASES[which]));
  }

  /** How authorizations go from now on. */
  authorizationEnds(end: MockAuthorizationEnd): void {
    this.next = end;
  }

  // ── Authorizing ──

  private authorize(reference: string, engine: ClaudeEngine, isSso = false): EngineAuthorization {
    const entry = this.runtime.findInstance(reference);
    const instance = entry.instance.id;
    const engines = enginesOf(entry.status);
    if (engine === 'desktop' && engines.desktop.state === 'signed_out') {
      throw new DaemonError(
        apiError('engine_signed_out', 'nobody is signed in to Claude Desktop', { engine }),
      );
    }
    for (const other of this.runtime.state.authorizations) {
      if (other.instance === instance && !isOver(other.state)) {
        this.move(other, { kind: 'cancelled' });
      }
    }
    const { email } = engines[engine];
    const authorization: EngineAuthorization = {
      id: crypto.randomUUID().replaceAll('-', ''),
      instance,
      engine,
      ...(email ? { email } : {}),
      ...(isSso ? { isSso } : {}),
      state: { kind: 'starting' },
      startedAt: this.runtime.timestamp(),
    };
    this.runtime.state.authorizations.push(authorization);
    this.move(authorization, { kind: 'starting' });
    void this.deps.startAccount(instance).then((isUp) => {
      if (isOver(authorization.state)) return;
      if (!isUp) {
        this.move(authorization, {
          kind: 'failed',
          error: apiError('instance_not_running', 'the account did not start'),
        });
        return;
      }
      this.later(900, () => this.wait(authorization));
    });
    return structuredClone(authorization);
  }

  private wait(authorization: EngineAuthorization): void {
    if (isOver(authorization.state)) return;
    const page = this.runtime.signInPage(PAGE);
    const request = {
      requestId: crypto.randomUUID(),
      instance: authorization.instance,
      url: page,
      createdAt: this.runtime.timestamp(),
    };
    this.runtime.state.logins.push(request);
    this.runtime.emit({ event: 'login.requested', data: request });
    this.move(authorization, {
      kind: 'waiting',
      request: request.requestId,
      ...(page === PAGE ? {} : { isAutomatic: true }),
    });
    this.openBrowser(authorization.instance);
    if (this.next === 'expired') this.later(2500, () => this.end(authorization, 'expired'));
    else if (this.runtime.isGuestBrowserActive()) {
      this.later(2500, () => this.finishByItself(authorization));
    }
  }

  /** The page signs in inside the account's Linux: the person agrees there, with no code. */
  private finishByItself(authorization: EngineAuthorization): void {
    if (authorization.state.kind !== 'waiting') return;
    this.move(authorization, { kind: 'checking' });
    this.later(1100, () => {
      if (authorization.state.kind !== 'checking') return;
      // No code, so none to refuse.
      this.end(authorization, this.next === 'codeRefused' ? 'done' : this.next);
    });
  }

  private submit(id: string, code: string): EngineAuthorization {
    const authorization = this.find(id);
    if (authorization.state.kind !== 'waiting') {
      throw new DaemonError(apiError('conflict', 'it does not wait for a code'));
    }
    const text = code.trim();
    if (text === '' || [...text].length > MAX_CODE_CHARS) {
      throw new DaemonError(apiError('invalid_request', 'not a code'));
    }
    const { request } = authorization.state;
    this.move(authorization, { kind: 'checking' });
    this.later(1100, () => {
      if (authorization.state.kind !== 'checking') return;
      if (this.next === 'codeRefused') {
        this.next = 'done';
        this.move(authorization, { kind: 'waiting', request, isCodeRefused: true });
        return;
      }
      this.end(authorization, this.next);
    });
    return structuredClone(authorization);
  }

  private end(authorization: EngineAuthorization, how: MockAuthorizationEnd): void {
    if (isOver(authorization.state)) return;
    const entry = this.runtime.findInstance(authorization.instance);
    const engines = enginesOf(entry.status);
    const email = engines[authorization.engine].email ?? CLI_EMAIL;
    switch (how) {
      case 'wrongAccount':
        this.move(authorization, { kind: 'wrong_account', expected: email, got: OTHER_EMAIL });
        return;
      case 'failed':
        this.move(authorization, {
          kind: 'failed',
          error: apiError('proxy_timeout', 'the sign-in page did not answer', {
            proxy: 'Osaka Home',
          }),
        });
        return;
      case 'expired':
        this.move(authorization, { kind: 'expired' });
        return;
      default: {
        const next =
          authorization.engine === 'cli'
            ? made(ready(email), engines.desktop)
            : made(engines.cli, ready(email));
        this.put(entry, next);
        this.move(authorization, { kind: 'done', email });
      }
    }
  }

  private openBrowser(instance: string) {
    const isBlocked = this.next === 'browserBlocked';
    return this.runtime.setBrowser({
      ...this.runtime.browserStatus(instance),
      state: isBlocked ? 'blocked' : 'running',
      unavailable: isBlocked ? 'proxyUnavailable' : null,
      error: null,
    });
  }

  private find(id: string): EngineAuthorization {
    const found = this.runtime.state.authorizations.find((each) => each.id === id);
    if (!found) throw new DaemonError(apiError('not_found', 'no such authorization'));
    return found;
  }

  private move(authorization: EngineAuthorization, state: EngineAuthorizationState): void {
    if (authorization.state.kind === 'waiting' && state.kind !== 'waiting') {
      const { request } = authorization.state;
      const { logins } = this.runtime.state;
      if (logins.some((each) => each.requestId === request)) {
        this.runtime.state.logins = logins.filter((each) => each.requestId !== request);
        this.runtime.emit({
          event: 'login.finished',
          data: { requestId: request, instance: authorization.instance, outcome: 'dismissed' },
        });
      }
    }
    authorization.state = state;
    this.runtime.emit({ event: 'engine.authorization', data: structuredClone(authorization) });
  }

  private put(entry: MockInstance, engines: ClaudeEngines): void {
    this.runtime.setStatus(entry, statusOf(engines));
    noteEngines(crewOf(this.runtime), entry.instance.id, engines);
  }

  private later(milliseconds: number, task: () => void): void {
    this.runtime.schedule(this.runtime.options.live ? milliseconds : 20, task);
  }
}

function isOver({ kind }: EngineAuthorizationState): boolean {
  return kind !== 'starting' && kind !== 'waiting' && kind !== 'checking';
}
