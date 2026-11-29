// 「這一輪結束後再更新」: which turns it waits for, and when it installs or asks again. Pure, so
// that the rules read in one place; `UpdateWaiter` applies them as time passes.
import type { UpdateInstallStage } from '@/ipc/client';
import type { ApiError } from '@/ipc/types';
import type { ChatInProgress } from './chatsInProgress';

/** How long the wait lasts before the person is asked again. */
export const WAIT_LIMIT_MS = 30 * 60_000;
/** A required update waits this long at most, then installs. */
export const REQUIRED_WAIT_LIMIT_MS = 10 * 60_000;
/** After the last awaited turn ends: time for a queued message or another turn to show. */
export const SETTLE_MS = 2000;

/** Why waiting ended without installing. */
export type WaitStop = 'timeout' | 'newWork';

export interface Waiting {
  kind: 'waiting';
  version: string;
  /** The server requires this version: the wait has a hard limit and never asks again. */
  isRequired: boolean;
  startedAt: number;
  deadline: number;
  /** The tabs Claude was at work in when the person chose to wait. */
  awaited: readonly string[];
  /** Of those, the ones whose work has ended; once ended, a tab stays so. */
  ended: readonly string[];
  /** Tabs that waited for an answer then: the person let those be interrupted. */
  excused: readonly string[];
  /** When the last awaited turn ended. */
  settledAt: number | null;
}

export type UpdateWait =
  | { kind: 'idle' }
  | Waiting
  /** Installing because the wait is over. */
  | { kind: 'installing'; version: string; stage: UpdateInstallStage | null }
  | { kind: 'stopped'; version: string; reason: WaitStop; waitedMs: number }
  | { kind: 'failed'; version: string; error: ApiError };

export const IDLE: UpdateWait = { kind: 'idle' };

export function startWaiting(
  version: string,
  isRequired: boolean,
  chats: readonly ChatInProgress[],
  now: number,
): Waiting {
  return {
    kind: 'waiting',
    version,
    isRequired,
    startedAt: now,
    deadline: now + (isRequired ? REQUIRED_WAIT_LIMIT_MS : WAIT_LIMIT_MS),
    awaited: chats.filter((chat) => chat.work === 'working').map((chat) => chat.tabId),
    ended: [],
    excused: chats.filter((chat) => chat.work === 'waiting').map((chat) => chat.tabId),
    settledAt: null,
  };
}

/** The server began to require the version while it waited: the shorter limit holds from now. */
export function requireNow(wait: Waiting, now: number): Waiting {
  if (wait.isRequired) return wait;
  return {
    ...wait,
    isRequired: true,
    deadline: Math.min(wait.deadline, now + REQUIRED_WAIT_LIMIT_MS),
  };
}

export interface WaitStep {
  wait: UpdateWait;
  install: boolean;
}

/**
 * One look at the chats. An awaited tab is done once Claude stops working in it and nothing
 * waits to be sent; a question it asks meanwhile keeps the wait going, since its turn has not
 * ended, unless the update is required (nobody can answer behind the required screen). When all
 * are done and a moment has passed: install, or, if other work has started since, ask again.
 * The limit asks again too; a required update installs at its limit whatever runs.
 */
export function stepWaiting(
  wait: Waiting,
  now: number,
  chats: readonly ChatInProgress[],
  isQueued: (tabId: string) => boolean,
): WaitStep {
  const install = { wait, install: true };
  if (now >= wait.deadline) {
    if (wait.isRequired) return install;
    return { wait: stopped(wait, 'timeout', now), install: false };
  }
  const work = new Map(chats.map((chat) => [chat.tabId, chat.work]));
  const goesOn = (tabId: string) =>
    wait.isRequired ? work.get(tabId) === 'working' : work.has(tabId) || isQueued(tabId);
  const newlyEnded = wait.awaited.filter((tabId) => !wait.ended.includes(tabId) && !goesOn(tabId));
  const ended = newlyEnded.length > 0 ? [...wait.ended, ...newlyEnded] : wait.ended;
  if (ended.length < wait.awaited.length) {
    const next =
      ended === wait.ended && wait.settledAt === null ? wait : { ...wait, ended, settledAt: null };
    return { wait: next, install: false };
  }
  if (wait.settledAt === null || now - wait.settledAt < SETTLE_MS) {
    const settledAt = wait.settledAt ?? now;
    const next =
      ended === wait.ended && settledAt === wait.settledAt ? wait : { ...wait, ended, settledAt };
    return { wait: next, install: false };
  }
  if (!wait.isRequired && chats.some((chat) => isNewWork(wait, chat))) {
    return { wait: stopped(wait, 'newWork', now), install: false };
  }
  return install;
}

/** Work the person did not see when choosing to wait. */
function isNewWork(wait: Waiting, chat: ChatInProgress): boolean {
  return chat.work === 'working' || !wait.excused.includes(chat.tabId);
}

function stopped(wait: Waiting, reason: WaitStop, now: number): UpdateWait {
  return { kind: 'stopped', version: wait.version, reason, waitedMs: now - wait.startedAt };
}

/** Awaited tabs still at work. */
export function pendingOf(wait: Waiting): string[] {
  return wait.awaited.filter((tabId) => !wait.ended.includes(tabId));
}

/** Whole minutes left, rounded up. */
export function minutesLeft(wait: Waiting, now: number): number {
  return Math.max(1, Math.ceil((wait.deadline - now) / 60_000));
}
