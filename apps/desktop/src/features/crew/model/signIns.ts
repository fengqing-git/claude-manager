// What an account's sign-in means to 協作 where it is not one with an account: a key is paid by
// use, and one that 協作 cannot reach is no sign-in that ended. No React and no words here.
import type { KeyInUse } from '@/features/claudeChat/engine/keyInUse';
import { turnedDown } from '@/features/claudeChat/transcript/turnErrors';
import { codexStatusOf, isOwnService } from '@/features/codexAccount/codexModel';
import {
  cliSignInKind,
  desktopSignInOf,
  enginesOf,
  isKeyDeclined,
  isSignedIn,
  terminalSignInOf,
} from '@/features/engines/engineModel';
import { isPaidByUse } from '@/features/quota/paidByUse';
import type {
  ClaudeEngine,
  ClaudeEngines,
  ClaudeSignInKind,
  CrewWorker,
  InstanceStatus,
  InstanceView,
  Provider,
  TeamMemberRef,
} from '@/ipc/types';
import { providerOfWorker } from './workers';

/** What `signed_out` comes to where it is not only that an account has to sign in again. */
export type SignInTrouble =
  /** Claude Desktop is signed in with an API, which 協作 cannot use. */
  | 'desktop_api'
  /** Set where a terminal's shell alone reads it. */
  | 'terminal_api'
  | 'terminal_token'
  /** What it works with in place of an account was refused, and there is no telling what that is. */
  | 'refused'
  /** The key or gateway, the long-lived token, or the key of a service that the person set. */
  | 'refused_api'
  | 'refused_token'
  | 'refused_service'
  /** The key its Codex was signed in with. */
  | 'refused_key'
  /** The key or the token, or an account's sign-in from before it: the words are said of both. */
  | 'either_api'
  | 'either_token'
  /** Signed out as ever, with a key set that the person declined: agreeing to it helps too. */
  | 'declined_key';

/** Whose fault a refusal is, where that is known. */
const REFUSED_KEYS: Readonly<Partial<Record<SignInTrouble, KeyInUse>>> = {
  refused_api: 'api',
  refused_token: 'token',
  refused_service: 'service',
  refused_key: 'signedInKey',
};

/** The key or token that the provider refused; undefined where it was none, or nobody knows. */
export function refusedKey(trouble: SignInTrouble | undefined): KeyInUse | undefined {
  return trouble && REFUSED_KEYS[trouble];
}

/** The key or token to look at should it go on, where a sign-in may be what was refused. */
export function doubtedKey(trouble: SignInTrouble | undefined): 'api' | 'token' | undefined {
  if (trouble === 'either_api') return 'api';
  return trouble === 'either_token' ? 'token' : undefined;
}

/**
 * `trouble` for a `signed_out` that `said` why: a sign-in that ended before the key was set is
 * not that key's fault, and of some words nobody can tell.
 */
export function troubleBy(
  trouble: SignInTrouble | undefined,
  said: string | undefined,
): SignInTrouble | undefined {
  const key = refusedKey(trouble);
  if (!key || !said) return trouble;
  switch (turnedDown(said, key)) {
    case 'signIn':
      return 'refused';
    case 'either':
      return key === 'token' ? 'either_token' : 'either_api';
    case 'key':
      return trouble;
  }
}

/** What is said in place of `signed_out`; undefined where that stays, whatever helps besides. */
export function saidInstead(
  trouble: SignInTrouble | undefined,
):
  | Exclude<
      SignInTrouble,
      'declined_key' | 'refused_api' | 'refused_service' | 'either_api' | 'either_token'
    >
  | undefined {
  switch (trouble) {
    case 'declined_key':
      return undefined;
    // A key is a key: only where it is mended differs.
    case 'refused_api':
    case 'refused_service':
      return 'refused_key';
    case 'either_api':
    case 'either_token':
      return 'refused';
    default:
      return trouble;
  }
}

export interface SignInReading {
  /** What there is to say of it, should it be `signed_out`. */
  trouble?: SignInTrouble | undefined;
  /** There is no plan whose limits could be told. */
  isPaidByUse?: boolean;
  /**
   * Its Claude was signed out as last read, and its Linux is off: a key set since is only known
   * once that starts, which 協作 does not do to read it.
   */
  isReadAtStart?: boolean;
}

/** A worker with what its account's sign-in says of it. */
export type ShownWorker = CrewWorker & SignInReading;

/**
 * The sign-in or key an account has where `engine` cannot use it; undefined where there is none, or
 * where signing in to `engine` again is what helps: its own sign-in ended.
 */
export function outOfReach(
  engines: ClaudeEngines,
  engine: ClaudeEngine,
): SignInTrouble | undefined {
  if (engine === 'cli' && isKeyDeclined(engines)) return 'declined_key';
  if (isSignedIn(engines[engine])) return undefined;
  // What a terminal reads is the CLI's: moved to where 協作 reads it, 桌面版 is as signed out as ever.
  const terminal = engine === 'cli' ? terminalSignInOf(engines) : undefined;
  if (terminal) return `terminal_${terminal}`;
  return desktopSignInOf(engines) === 'api' ? 'desktop_api' : undefined;
}

const REFUSALS = {
  api: 'refused_api',
  token: 'refused_token',
  unsure: 'refused',
} as const satisfies Record<ClaudeSignInKind, SignInTrouble>;

const isOff = ({ state: { kind } }: InstanceStatus) => kind === 'stopped' || kind === 'failed';

const READINGS: Record<Provider, (view: InstanceView, engine: ClaudeEngine) => SignInReading> = {
  claude: ({ status }, engine) => {
    const engines = enginesOf(status);
    const isCli = engine === 'cli' || engines.isOneSignIn === true;
    const kind = isCli ? cliSignInKind(engines) : undefined;
    if (kind) return { trouble: REFUSALS[kind], isPaidByUse: kind === 'api' };
    const trouble = outOfReach(engines, engine);
    const isSignedOut = isCli && trouble === undefined && engines.cli.state !== 'ready';
    return { trouble, ...(isSignedOut && isOff(status) ? { isReadAtStart: true } : {}) };
  },
  codex: (view) => {
    if (!isPaidByUse(view, 'codex')) return { trouble: undefined };
    const isService = isOwnService(codexStatusOf(view).signIn);
    return { trouble: isService ? 'refused_service' : 'refused_key', isPaidByUse: true };
  },
  antigravity: (view) =>
    isPaidByUse(view, 'antigravity')
      ? { trouble: 'refused', isPaidByUse: true }
      : { trouble: undefined },
};

/** What the sign-in `worker` uses in its account says; nothing for a program on this computer. */
export function signInReading(
  view: InstanceView | undefined,
  worker: TeamMemberRef,
  engine: ClaudeEngine,
): SignInReading {
  const provider = providerOfWorker(worker);
  return view && provider ? READINGS[provider](view, engine) : {};
}

/**
 * The worker as its account's sign-in has it. Paid by use, it has no windows: those still read are
 * of an account that was signed in before.
 */
export function workerWith(
  worker: CrewWorker,
  { trouble: read, isPaidByUse: isPaid, isReadAtStart }: SignInReading,
): ShownWorker {
  const trouble = troubleBy(read, worker.detail);
  if (isReadAtStart) return { ...worker, isReadAtStart };
  if (!isPaid) return trouble ? { ...worker, trouble } : worker;
  const { windows: _windows, ...rest } = worker;
  return { ...rest, trouble, isPaidByUse: true };
}
