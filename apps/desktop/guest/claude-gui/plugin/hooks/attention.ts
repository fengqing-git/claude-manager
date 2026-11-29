// Prompts that wait for the person in the terminal while the chat view has nothing to show for
// them: a question or a plan whose hook here a plugin above passed over, and a dialog that Claude
// Code itself says is waiting.
import type { EngineInterface, Timer } from 'claude-code';
import { cutText, push } from './channel.ts';

/** How long a question or a plan may go unseen by this plugin before the view is told. */
const UNSEEN_MS = 1500;
/**
 * How long a permission ask may stand, in a call whose classic events were sent past this plugin,
 * before the view is told: about when Claude Code itself would announce the dialog.
 */
const UNANSWERED_MS = 6000;
const MAX_MESSAGE_CHARS = 300;
/**
 * Permission modes that settle the engine's own ask with no dialog: auto mode's classifier allows
 * or refuses it, and `dontAsk` refuses it. A call allowed so then runs, however long, unattended.
 */
const DIALOGLESS_MODES: ReadonlySet<string> = new Set(['auto', 'dontAsk']);

interface Watched {
  /** This plugin's `classic.PreToolUse` hook was entered for the call. */
  isSeen: boolean;
  /** A permission request reached this plugin while the call was in flight. */
  isAsked: boolean;
  /** The view was told that the call waits in the terminal. */
  isAlerted: boolean;
  /** What waits to tell the view of the call. */
  timers: Timer[];
}

/** Tool calls in flight, by the call's id. */
const watched = new Map<string, Watched>();
/** Prompts the view is answering right now. */
let inView = 0;
/** The session's permission mode, as a classic event or a spawn from the main loop last said. */
let mode: string | null = null;
/** A classic notification reached this plugin, so Claude Code's own word on a dialog does too. */
let isNotified = false;

/** What a classic event or a spawn from the main loop says the session's permission mode is. */
export function noteMode(value: unknown) {
  if (typeof value === 'string' && value !== '') mode = value;
}

function raise(reason: string, message: string, skipped: boolean) {
  push({ kind: 'attention', reason, message: cutText(message, MAX_MESSAGE_CHARS), skipped });
}

/** The prompt a tool's own dialog is, for the two tools whose dialog no permission hook settles. */
export function promptOf(tool: unknown): 'question' | 'plan' | null {
  if (tool === 'AskUserQuestion') return 'question';
  return tool === 'ExitPlanMode' ? 'plan' : null;
}

function firstQuestion(input: Record<string, unknown>): string {
  const first: unknown = Array.isArray(input.questions) ? input.questions[0] : undefined;
  const text = (first as { question?: unknown } | null | undefined)?.question;
  return typeof text === 'string' ? text : '';
}

/**
 * Follows a call from before it runs until it ends or is abandoned; the function returned ends it.
 * A question or a plan still unseen by this plugin's own hook a moment in was sent past it by a
 * plugin above, and waits in the terminal.
 */
export function watchCall(
  $: EngineInterface,
  call: { id: unknown; tool: unknown; input: Record<string, unknown> },
  signal: AbortSignal,
): () => void {
  const { id, input } = call;
  if (typeof id !== 'string') return () => {};
  const state: Watched = { isSeen: false, isAsked: false, isAlerted: false, timers: [] };
  watched.set(id, state);
  const reason = promptOf(call.tool);
  if (reason) {
    state.timers.push(
      $.clock.after(UNSEEN_MS, () => {
        if (state.isSeen || watched.get(id) !== state) return;
        state.isAlerted = true;
        raise(reason, reason === 'question' ? firstQuestion(input) : '', true);
      }),
    );
  }
  const end = () => {
    for (const timer of state.timers) timer.cancel();
    if (watched.get(id) === state) watched.delete(id);
  };
  signal.addEventListener('abort', end, { once: true });
  return end;
}

/** This plugin's `classic.PreToolUse` hook was entered for the call. */
export function markSeen(id: unknown) {
  const state = typeof id === 'string' ? watched.get(id) : undefined;
  if (state) state.isSeen = true;
}

/**
 * The engine's verdict on the call is to ask. Where a plugin above sent the call's classic events
 * past this one, neither the request nor the notification of its dialog will come: an ask still
 * standing a while on waits in the terminal.
 *
 * Only a guess, since a call still running a while on may have been allowed long since: the
 * engine's own ask goes to the mode's decider, and in auto mode the classifier allows it with no
 * dialog. So none is made in such a mode, unless a plugin's or a classic hook's ask (`askedBy`),
 * which only a person answers; nor once a classic notification has reached this plugin, since
 * Claude Code then says itself when a dialog is up.
 */
export function noteAsk($: EngineInterface, id: unknown, askedBy: string | undefined) {
  const state = typeof id === 'string' ? watched.get(id) : undefined;
  if (!state || state.isSeen || isNotified) return;
  if (askedBy === undefined && mode !== null && DIALOGLESS_MODES.has(mode)) return;
  state.timers.push(
    $.clock.after(UNANSWERED_MS, () => {
      if (watched.get(id as string) !== state || state.isAsked || state.isAlerted) return;
      if (inView > 0) return;
      state.isAlerted = true;
      raise('permission', '', true);
    }),
  );
}

/** A permission request reached this plugin. It names no call, so it counts for each in flight. */
export function markAsked() {
  for (const state of watched.values()) state.isAsked = true;
}

/** Holds while the view is the one answering a prompt, so no dialog is reported for it. */
export async function whileInView<T>(answer: Promise<T>): Promise<T> {
  inView += 1;
  try {
    return await answer;
  } finally {
    inView -= 1;
  }
}

/**
 * Claude Code says a dialog is up in the terminal: the view is told, unless it is the one asking.
 * A plugin above may send the notification past this one, as it does other classic events; then
 * `watchCall` and `noteAsk` tell instead.
 */
export function noteNotification(type: string, message: string) {
  isNotified = true;
  if (type === 'elicitation_dialog') raise('elicitation', message, false);
  if (type !== 'permission_prompt' || inView > 0) return;
  const calls = [...watched.values()];
  // A question or a plan the view already heard of is this same dialog.
  if (calls.some((state) => state.isAlerted)) return;
  const wasReached = calls.some((state) => state.isSeen || state.isAsked);
  raise('permission', message, calls.length > 0 && !wasReached);
}
