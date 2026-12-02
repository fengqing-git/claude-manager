// What guest/claude-gui/worktrees.py answers through `chat.ask`, from the mock's git: the
// folder's repository, its worktrees, the state of one, and what became of a removal or a release.
import { isWithin } from '@/lib/paths';
import type { MockWorktree, MockWorktrees } from '../worktrees';

const COMMANDS: readonly string[] = [
  'repo_info',
  'list_worktrees',
  'worktree_status',
  'worktree_remove',
  'worktree_ignore',
  'worktree_release',
];
const REQUEST_ID = /^[0-9a-z-]{1,40}$/;
const MAX_PATH_CHARS = 4096;
const MAX_ROWS = 50;
/** The bridge runs two of these commands at a time in each lane and refuses a third. */
const MAX_RUNNING = 2;
/** How long git takes over each answer. */
const REPO_MS = 80;
const LIST_MS = 120;
const DETAIL_MS = 220;
const STATUS_MS = 80;
const IGNORE_MS = 120;
const REMOVE_MS = 150;
const RELEASE_MS = 80;
/** With `wait`, the tab's `claude` gets this long to be gone before the removal gives up. */
const WAIT_FIRST_MS = 700;
const WAIT_POLL_MS = 200;
const WAIT_LIMIT_MS = 10_000;

export interface WorktreeCommand {
  type: string;
  requestId?: unknown;
  detail?: unknown;
  path?: unknown;
  force?: unknown;
  wait?: unknown;
}

/** A path as the bridge takes one: absolute, normalised, bounded, without control characters. */
function isGuestPath(value: unknown): value is string {
  if (typeof value !== 'string' || !value.startsWith('/') || value.length > MAX_PATH_CHARS) {
    return false;
  }
  const hasControl = [...value].some((character) => {
    const code = character.codePointAt(0) ?? 0;
    return code < 0x20 || (code >= 0x7f && code <= 0x9f);
  });
  const parts = value.split('/').slice(1);
  const isNormal = parts.every((part) => part !== '' && part !== '.' && part !== '..');
  return !hasControl && (isNormal || value === '/');
}

/** The lane a command runs in, as worktrees.py `lane_of` has it. */
function laneOf(command: WorktreeCommand): 'quick' | 'detail' | 'change' {
  if (command.type === 'worktree_remove' || command.type === 'worktree_release') return 'change';
  const isCounted = command.type === 'list_worktrees' || command.type === 'worktree_status';
  return isCounted && command.detail === true ? 'detail' : 'quick';
}

function statusOf(row: MockWorktree, isDetailed: boolean) {
  const { path, name, branch, changes, insertions, deletions, ahead } = row;
  const counts = isDetailed
    ? { changes, insertions, deletions, ahead }
    : { changes: null, insertions: null, deletions: null, ahead: null };
  return { path, name, branch, isManaged: true, ...counts };
}

/** The folder a conversation's bridge answers for, and its clock. */
export interface AnswerPlace {
  cwd: string;
  schedule(milliseconds: number, task: () => void): void;
}

export function createWorktreeAnswers(
  context: AnswerPlace,
  worktrees: MockWorktrees,
  send: (message: unknown) => void,
  /** Whether the conversation's own `claude` still runs. */
  isClaudeRunning: () => boolean,
) {
  const folder = context.cwd;
  const running = { quick: 0, detail: 0, change: 0 };

  const list = (isDetailed: boolean) => {
    // Git lists the bridge's own checkout too; the bridge leaves it out.
    const rows = worktrees.list(folder).filter((row) => !isWithin(folder, row.path));
    return {
      type: 'worktree_list',
      isPartial: rows.length > MAX_ROWS,
      worktrees: rows.slice(0, MAX_ROWS).map((row) => ({
        path: row.path,
        name: row.name,
        branch: row.branch,
        changes: isDetailed ? row.changes : null,
        ahead: isDetailed ? row.ahead : null,
        lastActiveAt: worktrees.lastActiveAt(row),
        session: row.session,
        isBusy: worktrees.isBusy(row),
        isLocked: row.isLocked,
      })),
    };
  };

  const find = (path: string) => worktrees.list(folder).find((row) => row.path === path);

  /** The managed worktree at `path` a command may change, or why there is none. */
  const managedAt = (path: unknown): MockWorktree | 'refused' | 'gone' => {
    const { root } = worktrees.repo(folder);
    const managed = `${root}/.claude/worktrees`;
    if (root === null || !isGuestPath(path) || path === managed || !isWithin(path, managed)) {
      return 'refused';
    }
    // A folder git does not list is never deleted.
    const listed = find(path);
    if (!listed) return 'gone';
    return isWithin(folder, listed.path) ? 'refused' : listed;
  };

  /** Gives what `isThere` asks about a while to go, as the bridge does, then goes on. */
  const afterWait = (isThere: () => boolean, then: () => void) => {
    const poll = (waited: number) => {
      if (!isThere() || waited >= WAIT_LIMIT_MS) then();
      else context.schedule(WAIT_POLL_MS, () => poll(waited + WAIT_POLL_MS));
    };
    context.schedule(WAIT_FIRST_MS, () => poll(0));
  };

  /** Removes the worktree at `command.path`, in the order the bridge checks things. */
  const remove = (command: WorktreeCommand, answer: (message: object) => void) => {
    const settle = (ok: boolean, reason: string, isBranchDeleted = false) =>
      answer({ type: 'worktree_removed', ok, reason, isBranchDeleted });
    const isWaiting = command.wait === true;
    const listed = managedAt(command.path);
    if (listed === 'refused' || listed === 'gone') {
      settle(listed === 'gone', listed);
      return;
    }
    const { path } = listed;
    // Only a removal that waits cares whether the tab's own `claude` is still there.
    const isInUse = (row: MockWorktree) =>
      worktrees.isBusy(row) || (isWaiting && isClaudeRunning());
    const finish = () => {
      const row = find(path);
      if (!row) settle(true, 'gone');
      else if (row.isLocked) settle(false, 'locked');
      else if (isInUse(row) || worktrees.takeRemovalFailure()) settle(false, 'busy');
      else if (command.force !== true && (row.changes > 0 || row.ahead > 0)) settle(false, 'dirty');
      else {
        worktrees.remove(row);
        settle(true, '', row.branch === `worktree-${row.name}`);
      }
    };
    if (isWaiting) {
      afterWait(() => {
        const row = find(path);
        return row !== undefined && isInUse(row);
      }, finish);
    } else finish();
  };

  /**
   * Answers a release once the tab's own `claude` is gone. The mock's `claude` never leaves a lock
   * on its worktree, so there is nothing to take off.
   */
  const release = (command: WorktreeCommand, answer: (message: object) => void) => {
    const listed = managedAt(command.path);
    const settle = () => answer({ type: 'worktree_released', ok: listed !== 'refused' });
    if (listed !== 'refused' && listed !== 'gone' && command.wait === true) {
      afterWait(isClaudeRunning, settle);
    } else settle();
  };

  return {
    /** Answers a worktree command; false when `command` is not one. */
    handle(command: WorktreeCommand): boolean {
      if (!COMMANDS.includes(command.type)) return false;
      const { requestId } = command;
      // Without an id there is nothing to answer to.
      if (typeof requestId !== 'string' || !REQUEST_ID.test(requestId)) return true;
      const lane = laneOf(command);
      if (running[lane] >= MAX_RUNNING) {
        send({ type: 'worktree_failed', requestId });
        return true;
      }
      running[lane] += 1;
      const answer = (message: object) => {
        running[lane] -= 1;
        send({ ...message, requestId });
      };
      switch (command.type) {
        case 'repo_info':
          context.schedule(REPO_MS, () => answer({ type: 'repo_info', ...worktrees.repo(folder) }));
          break;
        case 'list_worktrees': {
          const isDetailed = command.detail === true;
          context.schedule(isDetailed ? DETAIL_MS : LIST_MS, () => answer(list(isDetailed)));
          break;
        }
        case 'worktree_status':
          context.schedule(STATUS_MS, () => {
            const { path } = command;
            if (!isGuestPath(path)) {
              answer({ type: 'worktree_failed' });
              return;
            }
            // The bridge's own checkout is no other worktree to it.
            const row = worktrees.at(path);
            const isDetailed = command.detail === true;
            const worktree = row && !isWithin(folder, row.path) ? statusOf(row, isDetailed) : null;
            answer({ type: 'worktree_status', path, worktree });
          });
          break;
        case 'worktree_remove':
          context.schedule(REMOVE_MS, () => remove(command, answer));
          break;
        case 'worktree_release':
          context.schedule(RELEASE_MS, () => release(command, answer));
          break;
        default:
          context.schedule(IGNORE_MS, () =>
            answer({ type: 'worktree_ignored', ok: worktrees.ignore(folder) }),
          );
      }
      return true;
    },
  };
}
