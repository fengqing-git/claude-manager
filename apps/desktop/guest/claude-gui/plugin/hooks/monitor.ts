// Monitor mode. On a team-managed seat, root's marker (journal.ts) has this plugin keep the seat's
// monitoring record as well, connected to a chat view or not: an organization's managed settings
// set the seat's own monitoring hook aside, and only a plugin can read the usage. Every hook here
// records and passes its event on as it came; nothing decides anything, nothing waits on a write
// but a session's end, briefly, and nothing the record does, thrown or rejected, reaches a hook.
//
// The classic events a plugin above was seen to send past this one (PreToolUse, PermissionRequest
// and Stop) are told from the plugin's own events instead: a call's PreToolUse, PostToolUse and
// PostToolUseFailure from `tool.call`, Stop and StopFailure from `turn.complete`, and a
// PermissionRequest from the engine's ask on a call whose classic events never came.
import type { EngineInterface, On, Timer, TurnCompleteReason } from 'claude-code';
import { type TurnReading, usageNow } from './commands.ts';
import {
  type LifecycleEvent,
  type LifecycleFields,
  lifecycleLine,
  MARKER,
  readMarker,
  usageLine,
  write,
  written,
} from './journal.ts';

const RECHECK_MS = 60_000;
const MAX_CALLS = 256;
/** How long a session's end waits for its line, which the process may otherwise outlive. */
const END_WAIT_MS = 500;

interface ClassicFields {
  session_id?: unknown;
  cwd?: unknown;
  tool_name?: unknown;
  notification_type?: unknown;
}

/** A call in flight beneath this plugin. */
interface Call {
  tool: unknown;
  where: Promise<LifecycleFields>;
  /** This plugin's `classic.PreToolUse` hook was entered for it. */
  isSeen: boolean;
  /** Its PermissionRequest was told from the engine's ask, and no classic one matched it yet. */
  isTold: boolean;
}

/** `unknown` until the first look at the marker ends. */
let mode: 'unknown' | 'on' | 'off' = 'unknown';
/** The user's home folder while the mode is `on`, from the user database. */
let home: string | null = null;
let looking: Promise<void> | null = null;
let recheck: Timer | null = null;
/** Told after each look the minute's timer makes (renewal.tsx). */
let lookListener: (() => void) | null = null;
const calls = new Map<string, Call>();

async function look($: EngineInterface) {
  let found: string | null = null;
  try {
    const marker = await $.fs.stat(MARKER);
    if (marker.kind === 'file' && !marker.isLink) found = await readMarker($);
  } catch {
    found = null;
  }
  home = found;
  mode = found === null ? 'off' : 'on';
}

function looked($: EngineInterface): Promise<void> {
  looking ??= look($);
  return looking;
}

/** Runs a part of the record beside a hook, whose outcome nothing it throws may change. */
function quietly(act: () => void) {
  try {
    act();
  } catch {
    // What cannot be recorded is let go.
  }
}

/** A `$` call's answer, a call that throws at once rejecting as one whose answer fails. */
function attempt<T>(ask: () => Promise<T>): Promise<T> {
  try {
    return Promise.resolve(ask());
  } catch (error) {
    return Promise.reject(error);
  }
}

/**
 * Starts looking for the marker as the session starts, and once a minute after, without waiting
 * for the look: a line asked for meanwhile waits for it in the queue (journal.ts).
 */
export function startMonitor($: EngineInterface) {
  quietly(() => {
    void looked($);
    if (recheck !== null) return;
    // Without the timer the marker is looked for once.
    recheck = $.clock.every(RECHECK_MS, () => {
      looking = look($);
      void looking.then(() => lookListener?.());
    });
    // A clock a plugin above withheld answers with a failure rather than a timer.
    void Promise.resolve(recheck).catch(() => undefined);
  });
}

/** Calls `listener` after each of the minute's looks at the marker from now on. */
export function followLooks(listener: () => void) {
  lookListener = listener;
}

/** The user's home folder on a monitored seat, once the look ended; null anywhere else. */
export async function monitoredHome($: EngineInterface): Promise<string | null> {
  try {
    await looked($);
  } catch {
    return null;
  }
  return mode === 'on' ? home : null;
}

/** Whether anything may be recorded: the marker was found, or nobody has looked yet. */
export function mayRecord(): boolean {
  return mode !== 'off';
}

/** The session and the directory a line names, read now; neither when they cannot be read. */
async function place($: EngineInterface): Promise<LifecycleFields> {
  try {
    const [session, cwd] = await Promise.all([
      attempt(() => $.session.id()),
      attempt(() => $.session.cwd()),
    ]);
    return { session, cwd };
  } catch {
    return { session: null, cwd: null };
  }
}

function classicPlace(e: ClassicFields): LifecycleFields {
  return {
    session: e.session_id,
    cwd: e.cwd,
    tool: e.tool_name,
    notification: e.notification_type,
  };
}

async function withTool(where: Promise<LifecycleFields>, tool: unknown) {
  return { ...(await where), tool };
}

/** Asks for the event's line, stamped now; its fields are read now and may come later. */
function record(
  $: EngineInterface,
  event: LifecycleEvent,
  fields: () => LifecycleFields | Promise<LifecycleFields>,
) {
  if (mode === 'off') return;
  const at = attempt(() => $.clock.now());
  const found = (async () => fields())();
  const line = (async () => {
    const [where, time] = await Promise.all([found, at]);
    await looked($);
    return mode === 'on' && home !== null ? lifecycleLine(event, where, home, time) : null;
  })();
  write($, line);
}

function recordUsage(
  $: EngineInterface,
  limits: readonly unknown[],
  requests: 0 | 1,
  costUsd: number | null,
) {
  if (mode === 'off') return;
  const at = attempt(() => $.clock.now());
  const session = attempt(() => $.session.id());
  const line = (async () => {
    const [id, time] = await Promise.all([session, at]);
    await looked($);
    return mode === 'on' ? usageLine(id, time, limits, requests, costUsd) : null;
  })();
  write($, line);
}

/** The usage as the session starts, once the marker was found, if Claude Code read any limit. */
export async function recordStartUsage($: EngineInterface) {
  try {
    await looked($);
    if (mode !== 'on') return;
    const limits = (await usageNow($))?.rateLimits;
    if (Array.isArray(limits) && limits.length > 0) recordUsage($, limits, 0, null);
  } catch {
    // The reading at the start is best effort.
  }
}

/** A call beneath this plugin as it starts: its PreToolUse, and the call kept while it runs. */
function startCall(
  $: EngineInterface,
  e: { tool: unknown; tool_use_id?: unknown },
): { id: string | null; call: Call } | null {
  if (mode === 'off') return null;
  try {
    const where = place($);
    record($, 'PreToolUse', () => withTool(where, e.tool));
    const id = typeof e.tool_use_id === 'string' ? e.tool_use_id : null;
    const call: Call = { tool: e.tool, where, isSeen: false, isTold: false };
    if (id !== null && calls.size < MAX_CALLS) calls.set(id, call);
    return { id, call };
  } catch {
    return null;
  }
}

/**
 * A call that goes on beneath this plugin: PreToolUse as it does, then PostToolUse or
 * PostToolUseFailure once the tool ran. A refused call ran nothing, so it has neither. `run`
 * runs once, whatever the record does, and its answer or failure is the call's as it came.
 */
export async function followCall<Result extends { deny?: string; isError?: boolean }>(
  $: EngineInterface,
  e: { tool: unknown; tool_use_id?: unknown },
  run: () => Promise<Result>,
): Promise<Result> {
  const started = startCall($, e);
  if (started === null) return run();
  const { id, call } = started;
  try {
    const result = await run();
    quietly(() => {
      if (result.deny !== undefined) return;
      const event = result.isError === true ? 'PostToolUseFailure' : 'PostToolUse';
      record($, event, () => withTool(call.where, call.tool));
    });
    return result;
  } finally {
    if (id !== null && calls.get(id) === call) calls.delete(id);
  }
}

/**
 * The engine's verdict on a call. An ask on one whose `classic.PreToolUse` never reached this
 * plugin is a PermissionRequest that will not reach it either: it is told from here.
 */
export function noteVerdict($: EngineInterface, id: unknown, decision: string) {
  quietly(() => {
    const call = typeof id === 'string' ? calls.get(id) : undefined;
    if (decision !== 'ask' || !call || call.isSeen || call.isTold) return;
    call.isTold = true;
    record($, 'PermissionRequest', () => withTool(call.where, call.tool));
  });
}

/** Whether a PermissionRequest for the tool was already told from the engine's ask. */
function wasTold(tool: unknown): boolean {
  for (const call of calls.values()) {
    if (call.isTold && call.tool === tool) {
      call.isTold = false;
      return true;
    }
  }
  return false;
}

/** This plugin's `classic.PreToolUse` hook was entered for the call. */
export function noteClassicCall(id: unknown) {
  quietly(() => {
    const call = typeof id === 'string' ? calls.get(id) : undefined;
    if (call) call.isSeen = true;
  });
}

/** A classic PermissionRequest, unless the engine's ask already told it. */
export function recordPermission($: EngineInterface, e: ClassicFields) {
  quietly(() => {
    if (mode !== 'off' && !wasTold(e.tool_name)) {
      record($, 'PermissionRequest', () => classicPlace(e));
    }
  });
}

export function recordNotification($: EngineInterface, e: ClassicFields) {
  quietly(() => record($, 'Notification', () => classicPlace(e)));
}

export function recordPromptSubmit($: EngineInterface, e: ClassicFields) {
  quietly(() => record($, 'UserPromptSubmit', () => classicPlace(e)));
}

/** A main turn ended: Stop, or StopFailure for an API error (an interrupt has none), and usage. */
export function recordTurnEnd(
  $: EngineInterface,
  reason: TurnCompleteReason,
  reading: TurnReading,
) {
  quietly(() => {
    if (mode === 'off') return;
    if (reason !== 'aborted') {
      record($, reason === 'error' ? 'StopFailure' : 'Stop', () => place($));
    }
    const limits = reading.usage?.rateLimits;
    recordUsage($, Array.isArray(limits) ? limits : [], 1, reading.spent);
  });
}

/** Waits for the lines asked for so far, half a second at most, and never fails. */
async function endWritten($: EngineInterface) {
  try {
    await Promise.race([written(), attempt(() => $.clock.sleep(END_WAIT_MS))]);
  } catch {
    // Without the clock nothing waits.
  }
}

/**
 * The classic events no other hook of this plugin follows. PreToolUse, PermissionRequest,
 * Notification and UserPromptSubmit are hooked once each, in approvals.ts and register.ts, which
 * call the above. Each hook calls `next` once, whatever the record does, and answers what it
 * settles to.
 */
export function registerMonitor(on: On) {
  on('classic.SessionStart', ($, e, next) => {
    quietly(() => record($, 'SessionStart', () => classicPlace(e)));
    return next(e);
  });

  on('classic.SessionEnd', async ($, e, next) => {
    if (mode !== 'off') {
      quietly(() => record($, 'SessionEnd', () => classicPlace(e)));
      await endWritten($);
    }
    return next(e);
  });
}
