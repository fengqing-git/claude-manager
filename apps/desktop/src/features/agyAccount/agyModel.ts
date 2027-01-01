// How an account's Antigravity stands: what its settings, its card, and a conversation that could
// not open go by.
import type { InstanceView, ProviderProblem, ProviderStatus } from '@/ipc/types';

export const AGY = 'antigravity';

type Status = Pick<InstanceView, 'status'>;

const UNREAD: ProviderStatus = {
  provider: AGY,
  setup: { kind: 'unknown' },
  signIn: { kind: 'unread' },
};

/** As last seen; an account that has it says nothing of it until it was first looked at. */
export function agyStatusOf({ status }: Status): ProviderStatus {
  return status.providers?.find(({ provider }) => provider === AGY) ?? UNREAD;
}

/** Whose address its key goes to, where that is not Google's: what is said there is not Google's. */
export function ownHost(view: Status): string | undefined {
  const { signIn } = agyStatusOf(view);
  return signIn.kind === 'apiKey' ? signIn.host : undefined;
}

export function hasAgy({ instance }: Pick<InstanceView, 'instance'>): boolean {
  return instance.hasAntigravity === true;
}

/** Running, or on its way there: what waits for the account's next start is about to begin. */
export function isComingUp({ status }: Status): boolean {
  return status.state.kind === 'starting' || status.state.kind === 'running';
}

export type AgyStage =
  /** The account does not have it, and it can be added. */
  | 'none'
  /** Not there yet: installed with the next start, being installed, or that went wrong. */
  | 'waiting'
  | 'installing'
  | 'failed'
  /** There, but its program does not run. */
  | 'down'
  /** There, by what it is signed in with. */
  | 'signedOut'
  | 'apiKey'
  | 'account'
  | 'ended'
  /** The account came in a copy, which leaves the sign-in where it was. */
  | 'leftBehind'
  /** Nobody looked yet, or a newer service says it in words this app does not know. */
  | 'unsure';

export function agyStage(view: InstanceView): AgyStage {
  if (!hasAgy(view)) return 'none';
  const { setup, version, signIn } = agyStatusOf(view);
  if (setup.kind === 'failed') {
    // A release from before is still named when a later installation fails.
    const isThere = version !== undefined && setup.error.code !== 'provider_not_installed';
    return isThere ? 'down' : 'failed';
  }
  if (setup.kind === 'waiting' || setup.kind === 'installing') return setup.kind;
  return signIn.kind === 'unread' || signIn.kind === 'unknown' ? 'unsure' : signIn.kind;
}

/** Signed in, whichever way: a key says nothing of whether the service takes it. */
export function isSignedIn(stage: AgyStage): boolean {
  return stage === 'apiKey' || stage === 'account';
}

/** Nobody is signed in to it, whatever became of whoever was. */
export function isSignedOutStage(stage: AgyStage): boolean {
  return stage === 'signedOut' || stage === 'ended' || stage === 'leftBehind';
}

/** Signing in is there to be done: nobody is, for all that is known, and it can work. */
export function awaitsAgySignIn(view: InstanceView): boolean {
  const stage = agyStage(view);
  return isSignedOutStage(stage) || stage === 'unsure';
}

/** The program is there, so that somebody can sign in, or in another way. */
export function canSignIn(view: InstanceView): boolean {
  return isSignedIn(agyStage(view)) || awaitsAgySignIn(view);
}

/** Why nobody can work with it, though it is installed and somebody is signed in. */
export function agyProblem(
  view: InstanceView,
): Exclude<ProviderProblem, { kind: 'unknown' }> | null {
  if (!hasAgy(view)) return null;
  const { problem } = agyStatusOf(view);
  return problem && problem.kind !== 'unknown' ? problem : null;
}

/** Whether a sign-in is under way; one that failed is over. */
export function isSigningIn(view: Status): boolean {
  const { signingIn } = agyStatusOf(view);
  return signingIn !== undefined && signingIn.step.kind !== 'failed';
}

/** Whether it waits for the person: its sign-in ended, or something keeps it from working. */
export function agyWaitsForPerson(view: InstanceView): boolean {
  return agyStage(view) === 'ended' || agyProblem(view) !== null;
}
