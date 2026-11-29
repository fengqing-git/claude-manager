// Questions to a bridge about the folder's repository, each paired with its answer by id. The
// bridge runs two at a time in each of its lanes (worktrees.py `lane_of`), so the rest wait their
// turn here: what tells a tab where it is never waits behind git counting changes on a slow
// shared folder, and a removal or a release waits behind neither.
import type { BridgeCommand } from '../protocol';
import { requestIdOf } from '../requestIds';
import type { WorktreeMessage } from './worktreeProtocol';

/** A bridge not answering by then has gone quiet. It cuts its own git short a little earlier. */
export const ANSWER_TIMEOUT_MS = 30_000;
/** Closing a tab waits up to this long to learn what its worktree holds, asking meanwhile. */
export const CLOSE_CHECK_TIMEOUT_MS = 30_000;
/** A removal waits for the tab's `claude` to be gone, then for git. */
export const REMOVAL_TIMEOUT_MS = 90_000;
/** A question given up on keeps its place this much longer, unless the bridge answers it first. */
const STRAY_MS = 60_000;
const MAX_IN_FLIGHT = 2;

/** One bridge, as its questions see it. It stays the same object for as long as the bridge lives. */
export interface BridgePort {
  send(command: BridgeCommand): void;
  close(): void;
}

const ANSWER_TYPES = {
  repo_info: 'repo_info',
  list_worktrees: 'worktree_list',
  worktree_status: 'worktree_status',
  worktree_remove: 'worktree_removed',
  worktree_ignore: 'worktree_ignored',
  worktree_release: 'worktree_released',
} as const;

type WorktreeCommand = Extract<BridgeCommand, { type: keyof typeof ANSWER_TYPES }>;
type Lane = 'quick' | 'detail' | 'change';
/** A command without its id, which is given here. */
export type WorktreeQuestion = WorktreeCommand extends infer Command
  ? Command extends WorktreeCommand
    ? Omit<Command, 'requestId'>
    : never
  : never;
export type WorktreeAnswer<Q extends WorktreeQuestion> = Extract<
  WorktreeMessage,
  { type: (typeof ANSWER_TYPES)[Q['type']] }
>;

/** The bridge's lane for a question, as worktrees.py `lane_of` has it. */
export function laneOf(question: WorktreeQuestion): Lane {
  switch (question.type) {
    case 'worktree_remove':
    case 'worktree_release':
      return 'change';
    case 'list_worktrees':
    case 'worktree_status':
      return question.detail ? 'detail' : 'quick';
    default:
      return 'quick';
  }
}

interface Pending {
  port: BridgePort;
  question: WorktreeQuestion;
  lane: Lane;
  isSent: boolean;
  /** Nobody waits for it any more, but the bridge may still be running it. */
  isAbandoned: boolean;
  timer: number;
  resolve(answer: WorktreeMessage | null): void;
  done: Promise<unknown>;
}

/** In the order asked, which is the order sent. */
const pending = new Map<string, Pending>();
let nextRequest = 1;

function sendWaiting(port: BridgePort): void {
  const inFlight: Record<Lane, number> = { quick: 0, detail: 0, change: 0 };
  for (const request of pending.values())
    if (request.port === port && request.isSent) inFlight[request.lane] += 1;
  for (const [requestId, request] of pending) {
    if (request.port !== port || request.isSent || inFlight[request.lane] >= MAX_IN_FLIGHT)
      continue;
    request.isSent = true;
    inFlight[request.lane] += 1;
    port.send({ ...request.question, requestId } as BridgeCommand);
  }
}

/**
 * Nobody waits for the answer any more. A question the bridge still runs keeps its place, so the
 * bridge never runs more than it may; one still waiting its turn leaves.
 */
function giveUp(requestId: string): void {
  const request = pending.get(requestId);
  if (!request || request.isAbandoned) return;
  if (!request.isSent) {
    finish(requestId, null);
    return;
  }
  window.clearTimeout(request.timer);
  request.isAbandoned = true;
  request.resolve(null);
  request.timer = window.setTimeout(() => finish(requestId, null), STRAY_MS);
}

/** Ends a question. The place it held goes to the next one waiting, unless the bridge is gone. */
function finish(requestId: string, answer: WorktreeMessage | null, isBridgeGone = false): void {
  const request = pending.get(requestId);
  if (!request) return;
  window.clearTimeout(request.timer);
  pending.delete(requestId);
  request.resolve(answer);
  if (!isBridgeGone) sendWaiting(request.port);
}

/**
 * Asks a bridge and resolves to its answer; null when it could not run the command, answered
 * something else, or said nothing within `timeoutMs` of the asking, the wait for its turn included.
 */
export function askWorktree<Q extends WorktreeQuestion>(
  port: BridgePort,
  question: Q,
  timeoutMs = ANSWER_TIMEOUT_MS,
): Promise<WorktreeAnswer<Q> | null> {
  const requestId = requestIdOf('w', nextRequest++);
  let resolve: Pending['resolve'] = () => {};
  const done = new Promise<WorktreeMessage | null>((settle) => {
    resolve = settle;
  });
  const timer = window.setTimeout(() => giveUp(requestId), timeoutMs);
  pending.set(requestId, {
    port,
    question,
    lane: laneOf(question),
    isSent: false,
    isAbandoned: false,
    timer,
    resolve,
    done,
  });
  sendWaiting(port);
  return done as Promise<WorktreeAnswer<Q> | null>;
}

/** An answer counts only from the bridge that was asked, and only as the answer to that question. */
export function receiveWorktree(port: BridgePort, message: WorktreeMessage): void {
  const request = pending.get(message.requestId);
  if (!request || request.port !== port || !request.isSent) return;
  const isAnswer = message.type === ANSWER_TYPES[request.question.type];
  finish(message.requestId, isAnswer && !request.isAbandoned ? message : null);
}

/**
 * Nobody waits for this bridge's answers any more. With `isAlive` a removal goes on to its
 * answer, and whatever else the bridge is still running keeps its place among the two.
 */
export function abandonWorktreeRequests(port: BridgePort, isAlive = false): void {
  for (const [requestId, request] of [...pending]) {
    if (request.port !== port) continue;
    if (!isAlive) {
      finish(requestId, null, true);
    } else if (request.question.type !== 'worktree_remove') {
      giveUp(requestId);
    }
  }
}

/** Resolves once no removal is under way on the bridge; null when none is. */
export function removalsOn(port: BridgePort): Promise<void> | null {
  const removals = [...pending.values()].filter(
    (request) => request.port === port && request.question.type === 'worktree_remove',
  );
  if (removals.length === 0) return null;
  return Promise.all(removals.map((request) => request.done)).then(() => undefined);
}
