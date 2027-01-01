// The two sign-ins an account's conversations and 協作 can work with (docs/engines.md): 「CLI」,
// Claude Code's own, and 「桌面版」, the account Claude Desktop is signed in with. No React and no
// words here.
import type {
  ClaudeEngine,
  ClaudeEngineSetting,
  ClaudeEngineState,
  ClaudeEngines,
  ClaudeSignInKind,
  InstanceStatus,
  InstanceView,
} from '@/ipc/types';

export const CLAUDE_ENGINES: readonly ClaudeEngine[] = ['cli', 'desktop'];
export const ENGINE_SETTINGS: readonly ClaudeEngineSetting[] = ['auto', ...CLAUDE_ENGINES];

const SIGNED_OUT: ClaudeEngineState = { state: 'signed_out' };

/**
 * A Claude Desktop that named no account: with an API, which conversations cannot use, or there is
 * no telling before its Code tab is used.
 */
export type DesktopSignIn = 'api' | 'unsure';
export type KnownEngines = ClaudeEngines & { desktopSignIn?: DesktopSignIn };

/** Why 桌面版 is not simply signed out; undefined where it is, or somebody is signed in. */
export function desktopSignInOf(engines: KnownEngines): DesktopSignIn | undefined {
  return isSignedIn(engines.desktop) ? undefined : engines.desktopSignIn;
}

/** What the CLI works with where that is not an account; undefined for an account, or nobody. */
export function cliSignInKind(engines: ClaudeEngines): ClaudeSignInKind | undefined {
  return engines.cli.state === 'ready' ? engines.cli.signInKind : undefined;
}

/**
 * A key is set for the CLI, and the person declined it when Claude Code asked, as Enter alone does.
 * They sign in, or agree to it after all in Claude Code's `/config`. False while the CLI works.
 */
export function isKeyDeclined(engines: ClaudeEngines): boolean {
  return engines.cli.state !== 'ready' && engines.apiKey === 'refused';
}

/**
 * What only a `claude` typed in a terminal works with, set where a terminal's shell alone reads
 * it: conversations cannot use it. Undefined while the CLI works, where there is none, and where a
 * declined key says more.
 */
export function terminalSignInOf(engines: ClaudeEngines): 'api' | 'token' | undefined {
  const isMoot = engines.cli.state === 'ready' || isKeyDeclined(engines);
  const kind = isMoot ? undefined : engines.terminalSignIn;
  return kind === 'unsure' ? undefined : kind;
}

/** An account's sign-ins; what a daemon from before engines says of them otherwise. */
export function enginesOf(status: InstanceStatus): ClaudeEngines {
  if (status.engines) return status.engines;
  const { signedInAs: email, signedInFromDesktop, signInEnded } = status;
  if (!email) return { cli: SIGNED_OUT, desktop: SIGNED_OUT };
  if (signedInFromDesktop) {
    return { cli: SIGNED_OUT, desktop: { state: 'needs_authorization', email }, auto: 'desktop' };
  }
  return {
    cli: { state: signInEnded ? 'ended' : 'ready', email },
    desktop: SIGNED_OUT,
    auto: 'cli',
  };
}

/** The engine a conversation works with: its own choice, the account's, or what 自動 comes to. */
export function resolveEngine(
  engines: ClaudeEngines,
  choice: ClaudeEngine | undefined,
  setting: ClaudeEngineSetting,
): ClaudeEngine {
  if (choice) return choice;
  return setting === 'auto' ? (engines.auto ?? 'cli') : setting;
}

/** Someone signed in to it, whether or not it can work now. */
export function isSignedIn(state: ClaudeEngineState): boolean {
  return state.state !== 'signed_out';
}

/** There are two sign-ins to choose between. */
export function hasChoice(engines: ClaudeEngines): boolean {
  return isSignedIn(engines.cli) && isSignedIn(engines.desktop) && engines.isOneSignIn !== true;
}

/** Whether a conversation says which engine it works with: a choice, or not the obvious one. */
export function showsEngine(engines: ClaudeEngines, inUse: ClaudeEngine): boolean {
  if (engines.isOneSignIn) return false;
  return hasChoice(engines) || (engines.auto !== undefined && inUse !== engines.auto);
}

/** Both are signed in, as two different people. */
export function hasTwoEmails(engines: ClaudeEngines): boolean {
  const { cli, desktop } = engines;
  if (!cli.email || !desktop.email || engines.isOneSignIn) return false;
  return cli.email.toLowerCase() !== desktop.email.toLowerCase();
}

/** What has to happen before an engine can work; null when it can. */
export type EngineNeed =
  /** Claude Desktop is signed in; Claude Code has no sign-in for that account yet. */
  | { kind: 'authorize'; engine: 'desktop'; email?: string; authorizedAs?: string }
  /** Its sign-in ended. */
  | { kind: 'ended'; engine: ClaudeEngine; email?: string }
  /** Nobody is signed in to it, but the other one is there. */
  | { kind: 'signIn'; engine: ClaudeEngine }
  | { kind: 'nobody' };

export function needOf(engines: ClaudeEngines, engine: ClaudeEngine): EngineNeed | null {
  const { state, email, authorizedAs } = engines[engine];
  const whose = email ? { email } : {};
  switch (state) {
    case 'ready':
      return null;
    case 'needs_authorization':
      return {
        kind: 'authorize',
        engine: 'desktop',
        ...whose,
        ...(authorizedAs ? { authorizedAs } : {}),
      };
    case 'ended':
      return { kind: 'ended', engine, ...whose };
    case 'signed_out':
      return CLAUDE_ENGINES.some((each) => isSignedIn(engines[each]))
        ? { kind: 'signIn', engine }
        : { kind: 'nobody' };
  }
}

export const otherEngine = (engine: ClaudeEngine): ClaudeEngine =>
  engine === 'cli' ? 'desktop' : 'cli';

/**
 * Claude Code's own sign-in ended and the account works with it: nothing goes on there until
 * someone signs in again.
 */
export function cliSignInEnded({ instance, status }: InstanceView): boolean {
  const engines = enginesOf(status);
  if (!status.signInEnded && engines.cli.state !== 'ended') return false;
  return needOf(engines, resolveEngine(engines, undefined, instance.engine)) !== null;
}
