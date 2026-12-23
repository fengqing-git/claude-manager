// Takes a conversation to the account's Claude Desktop (docs/claude-desktop.md〈在桌面版繼續〉):
// what works on it here ends only as the person says, Claude Desktop is opened where it must,
// and the daemon ends it here and hands it over.
import type { DesktopStatuses } from '@/features/accounts/desktop/desktopStatuses';
import { accountTabHolding } from '@/features/claudeChat/history/historyActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DaemonClient } from '@/ipc/client';
import type { DesktopAppBridge } from '@/ipc/desktopApp';
import { toApiError } from '@/ipc/errors';
import type { ApiError, DesktopAnswer } from '@/ipc/types';
import { bringUp } from './desktopUp';
import {
  dropMove,
  isStripShown,
  type MoveProblem,
  type MoveSubject,
  moveKey,
  showMove,
  useMoves,
} from './moves';
import { type Work, workHere } from './work';

/** Most refusals come at once: nothing shows before this. */
const SHOW_AFTER_MS = 300;
/** Looked at again while it is waited for, the daemon takes longer only to hand it over. */
const SHOW_HANDING_AFTER_MS = 2500;
/** How often what it does here is looked at, and the daemon asked where nothing here shows it. */
const LOOK_EVERY_MS = 1000;
const ASK_EVERY_MS = 4000;
/** What shows here may be old, as an account's tasks are once its page is off the screen. */
const ASK_ANYWAY_MS = 20_000;
/** Claude Desktop may take minutes to install: what works here by then may be something new. */
const AGREED_FOR_MS = 60_000;
/** Claude Desktop said it was up and is not there: it may only be on its way out. */
const REOPEN_AFTER_MS = 1500;
const MAX_OPENINGS = 2;

const UNKNOWN_WORK: Work = { kind: 'busy', tasks: 0, queued: 0, isKept: false };
/** Claude Desktop went away before it could take the conversation. */
const CLOSED: MoveProblem = { kind: 'answer', answer: 'closed' };

/** After what it does here is done, or at once, which cuts that off. */
export type MoveChoice = 'wait' | 'stop';

export interface MoveTools {
  client: Pick<DaemonClient, 'call'>;
  bridge: DesktopAppBridge;
  statuses: DesktopStatuses;
  /** What becomes of the work it still does here; null leaves the conversation here. */
  ask(work: Work): Promise<MoveChoice | null>;
  /** It is in Claude Desktop now: resolves once the person can see so. */
  went(subject: MoveSubject): Promise<void>;
  /** Why it did not go, for a person who sees no strip of the account. */
  report(problem: MoveProblem): void;
}

class Run {
  private readonly controller = new AbortController();
  private wake: () => void = () => {};
  private agreedAt: number | null = null;

  constructor(
    readonly key: string,
    readonly subject: MoveSubject,
  ) {}

  get signal(): AbortSignal {
    return this.controller.signal;
  }

  get isCancelled(): boolean {
    return this.signal.aborted;
  }

  /** The person agreed, not long ago, that what it does here is cut off. */
  get mayCutOff(): boolean {
    return this.agreedAt !== null && Date.now() - this.agreedAt < AGREED_FOR_MS;
  }

  cancel(): void {
    this.controller.abort();
    this.wake();
  }

  goNow(): void {
    this.agreedAt = Date.now();
    this.wake();
  }

  /** Over early when the person cancels or will not wait. */
  pause(ms: number): Promise<void> {
    return new Promise((resolve) => {
      const timer = window.setTimeout(resolve, ms);
      this.wake = () => {
        window.clearTimeout(timer);
        resolve();
      };
    });
  }
}

const runs = new Map<string, Run>();

/** Pressed again while it is on its way, nothing more happens; after a cancel it starts afresh. */
export async function startMove(tools: MoveTools, subject: MoveSubject): Promise<void> {
  const key = moveKey(subject.instance, subject.session);
  if (runs.get(key)?.isCancelled === false) return;
  const run = new Run(key, subject);
  runs.set(key, run);
  const end = await go(tools, run).catch(
    (error): MoveProblem => ({ kind: 'refused', error: toApiError(error) }),
  );
  const isLast = () => runs.get(key) === run;
  if (end === 'went' && isLast()) await tools.went(subject);
  // The one started after a cancel says how it went.
  if (!isLast()) return;
  runs.delete(key);
  if (end === 'left' || end === 'went') {
    dropMove(key);
    return;
  }
  // Said here, so the account does not say it a second time.
  if (end.kind === 'opening') tools.statuses.forgetFailure(subject.instance);
  showMove(subject, { kind: 'failed', problem: end });
  if (!isStripShown(subject.instance)) tools.report(end);
}

/** The person leaves the conversation here, or read why it did not go. */
export function dismissMove(key: string): void {
  runs.get(key)?.cancel();
  dropMove(key);
}

/** The person will not wait for what it does here. */
export function moveNow(key: string): void {
  runs.get(key)?.goNow();
}

function isAccountStopped(error: ApiError): boolean {
  return error.code === 'instance_not_running';
}

/** Linux does not run, or Claude Desktop is not open in it. */
function isNotOpen(error: ApiError): boolean {
  return isAccountStopped(error) || (error.code === 'not_found' && error.params?.app === 'claude');
}

/** Something in the account's Linux works on it. */
function isAtWork(error: ApiError): boolean {
  return error.code === 'conversation_in_use' && error.params?.place === 'linux';
}

async function go(tools: MoveTools, run: Run): Promise<MoveProblem | 'went' | 'left'> {
  const { subject } = run;
  let isAsked = false;
  let openings = 0;
  while (!run.isCancelled) {
    const mayCutOff = run.mayCutOff;
    let error: ApiError;
    try {
      const answer = await hand(tools, run, mayCutOff);
      return answer === 'opened' ? 'went' : { kind: 'answer', answer };
    } catch (thrown) {
      error = toApiError(thrown);
    }
    if (run.isCancelled) break;
    // Stopped by the person while it was waited for: only they start it again.
    if (isAsked && isAccountStopped(error)) return { kind: 'refused', error };
    if (isNotOpen(error)) {
      if (openings === MAX_OPENINGS) return CLOSED;
      showMove(subject, { kind: 'opening' });
      if (openings > 0) await run.pause(REOPEN_AFTER_MS);
      openings += 1;
      const up = await bringUp(tools.bridge, tools.statuses, subject.instance, run.signal);
      if (up.kind === 'left') return 'left';
      if (up.kind === 'failed') return { kind: 'opening', error: up.error };
      if (up.kind === 'closed') return CLOSED;
    } else if (isAtWork(error) && !mayCutOff) {
      if (!isAsked && !run.mayCutOff) {
        isAsked = true;
        showMove(subject, { kind: 'asking' });
        const choice = await tools.ask(workHere(subject) ?? UNKNOWN_WORK);
        if (choice === null) return 'left';
        if (choice === 'stop') run.goNow();
      }
      // Asked once in a dialog: from then on the strip has the choice, over nothing else open.
      if (!run.mayCutOff) await untilDone(run);
    } else return { kind: 'refused', error };
  }
  return 'left';
}

/**
 * Has the daemon hand it over. What shows meanwhile holds back for the answers that come at
 * once, but not once the conversation ends here.
 */
async function hand(
  { client, statuses }: MoveTools,
  run: Run,
  stop: boolean,
): Promise<DesktopAnswer> {
  const { key, subject } = run;
  const { instance, slot, session } = subject;
  const shown = useMoves.getState().moves[key]?.step.kind;
  const isUp = statuses.get(instance)?.phase === 'running';
  const show = (kind: 'opening' | 'handing') => {
    if (!run.isCancelled) showMove(subject, { kind });
  };
  const after =
    shown === 'failed' ? 0 : shown === 'waiting' ? SHOW_HANDING_AFTER_MS : SHOW_AFTER_MS;
  // Asked though it still seems at work here, it goes on waiting until its tab ends.
  const isLikelyBusy = shown === 'waiting' && workHere(subject) !== null;
  const timer = isLikelyBusy
    ? undefined
    : window.setTimeout(() => show(isUp || shown === 'waiting' ? 'handing' : 'opening'), after);
  const holder = accountTabHolding(slot, session);
  const unwatch = useTerminalStore.subscribe(() => {
    if (holder === null || accountTabHolding(slot, session) !== null) return;
    unwatch();
    window.clearTimeout(timer);
    show('handing');
  });
  try {
    const { answer } = await client.call('conversations.continueInDesktop', {
      instance,
      session,
      stop,
    });
    return answer;
  } finally {
    window.clearTimeout(timer);
    unwatch();
  }
}

/** Until what it does here looks done, or may be without it, or the person will not wait for it. */
async function untilDone(run: Run): Promise<void> {
  const askAt = Date.now() + ASK_ANYWAY_MS;
  let work = workHere(run.subject);
  let shown = work?.kind ?? UNKNOWN_WORK.kind;
  showMove(run.subject, { kind: 'waiting', work: shown });
  do {
    await run.pause(work ? LOOK_EVERY_MS : ASK_EVERY_MS);
    if (run.isCancelled || run.mayCutOff) return;
    work = workHere(run.subject);
    if (work && work.kind !== shown) {
      shown = work.kind;
      showMove(run.subject, { kind: 'waiting', work: shown });
    }
  } while (work && Date.now() < askAt);
}
