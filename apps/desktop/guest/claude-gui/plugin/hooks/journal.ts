// The event file of a team-managed seat's monitoring hook (crates/cm-instance/src/monitor_hooks),
// as this plugin adds to it in monitor mode: the lines `hook.py` writes for the same events, each
// marked `"src":"cm"`, a line of the account's usage, and a line when the API's safeguards stop
// Claude (or may have). A line holds an event's name, the session id, the last name of the
// session's folder, the kind of tool and the time, the usage figures, or a refusal's category, and
// in a session of Claude Desktop's the address that is signed in with: never a prompt, a reply, a
// tool's input or output, a path, what a file holds or what the API said of a refusal beyond its
// category.
import type { EngineInterface } from 'claude-code';

/** Root's file that makes a seat a monitored one. */
export const MARKER = '/etc/claude-manager/monitored';

const PYTHON = '/usr/bin/python3';
const MAX_SESSION = 64;
const MAX_PROJECT = 128;
/** The longest line the hook's follower reads (helper.py, line.rs); a longer one is not written. */
const MAX_LINE = 2048;
/** Rate limits as the daemon reads them (crates/cm-instance/src/monitor_hooks/line.rs). */
const MAX_LIMITS = 8;
const LIMIT_KIND = /^[A-Za-z0-9._:-]{1,64}$/;
/** Claude Code reports 0 to 100, past 100 on an exceeded spend limit. */
const MAX_PERCENT = 10_000;
/** `YYYY-MM-DDTHH:MM:SS`, a fraction of 1 to 9 digits or none, then `Z`, `±HH:MM` or `±HHMM`. */
const RESETS_AT = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{1,9})?(?:Z|[+-]\d{2}:?\d{2})$/;
const SESSION = /^[A-Za-z0-9._:-]+$/;
/** A refusal's category as the server takes it, kept exactly as the API gave it or not at all. */
const CATEGORY = /^[a-z0-9][a-z0-9_.-]{0,63}$/;
const NOT_PRINTABLE = /[\p{Cc}\p{Cf}\p{Cs}\p{Co}\p{Cn}\p{Zl}\p{Zp}\p{Zs}]/u;
const MAX_EMAIL = 254;
const MAX_PENDING = 512;
const MAX_BATCH = 64;
const RUN_TIMEOUT_MS = 5000;

export type LifecycleEvent =
  | 'SessionStart'
  | 'SessionEnd'
  | 'UserPromptSubmit'
  | 'PreToolUse'
  | 'PostToolUse'
  | 'PostToolUseFailure'
  | 'PermissionRequest'
  | 'Notification'
  | 'Stop'
  | 'StopFailure';

const TOOL_EVENTS: ReadonlySet<LifecycleEvent> = new Set([
  'PreToolUse',
  'PostToolUse',
  'PostToolUseFailure',
]);
const KINDS: ReadonlyMap<string, string> = new Map([
  ['Edit', 'editing'],
  ['Write', 'editing'],
  ['MultiEdit', 'editing'],
  ['NotebookEdit', 'editing'],
  ['Bash', 'running'],
  ['BashOutput', 'running'],
  ['KillShell', 'running'],
  ['PowerShell', 'running'],
  ['Monitor', 'running'],
  ['Read', 'reading'],
  ['Glob', 'reading'],
  ['Grep', 'reading'],
  ['LS', 'reading'],
  ['WebFetch', 'browsing'],
  ['WebSearch', 'browsing'],
  ['Task', 'delegating'],
  ['Agent', 'delegating'],
  ['AskUserQuestion', 'question'],
  ['ExitPlanMode', 'question'],
]);
const NOTIFICATIONS: ReadonlyMap<unknown, string> = new Map([
  ['permission_prompt', 'permission'],
  ['idle_prompt', 'idle'],
  ['elicitation_dialog', 'question'],
  ['elicitation_url_dialog', 'question'],
]);

/**
 * Root's part, run as `python3 -IS -c`: `check` says whether the marker is root's, a regular file
 * and in folders of root's that nobody else may write to, and prints the user's home folder from
 * the user database; `append` checks the marker again and appends the lines on standard input to
 * the event file as `hook.py` does, one write for each.
 */
const SCRIPT = String.raw`import fcntl, json, os, pwd, stat, sys, time

MARKER = "/etc/claude-manager/monitored"
FOLDER = (".local", "state", "claude-manager")
NAME = "monitor-events.jsonl"
MAX_FILE = 8 << 20
MAX_LINE = 2048
MAX_INPUT = 1 << 20
LOCK_TRIES = 20


def is_root_only(path, is_kind):
    info = os.lstat(path)
    return is_kind(info.st_mode) and info.st_uid == 0 and not info.st_mode & 0o022


def is_marked():
    try:
        if not is_root_only(MARKER, stat.S_ISREG):
            return False
        folder = os.path.dirname(MARKER)
        while True:
            if not is_root_only(folder, stat.S_ISDIR):
                return False
            if folder == "/":
                return True
            folder = os.path.dirname(folder)
    except OSError:
        return False


def lock(descriptor):
    for _ in range(LOCK_TRIES):
        try:
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return
        except OSError:
            time.sleep(0.005)


def append(home, lines):
    folder = os.path.join(home, *FOLDER)
    os.makedirs(folder, mode=0o700, exist_ok=True)
    flags = os.O_WRONLY | os.O_APPEND | os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC
    descriptor = os.open(os.path.join(folder, NAME), flags, 0o600)
    try:
        lock(descriptor)
        for line in lines:
            if os.fstat(descriptor).st_size + len(line) <= MAX_FILE:
                os.write(descriptor, line)
    finally:
        os.close(descriptor)


def lines_of(data):
    for line in data.split(b"\n"):
        if 0 < len(line) <= MAX_LINE and all(32 <= byte < 127 for byte in line):
            yield line + b"\n"


def main(operation):
    if not is_marked():
        return 1
    home = pwd.getpwuid(os.getuid()).pw_dir
    if operation == "check":
        sys.stdout.write(json.dumps({"home": home}))
        return 0
    if operation == "append":
        data = sys.stdin.buffer.read(MAX_INPUT + 1)
        if len(data) <= MAX_INPUT:
            append(home, list(lines_of(data)))
        return 0
    return 2


try:
    code = main(sys.argv[1] if len(sys.argv) > 1 else "")
    sys.stdout.flush()
except BaseException:
    code = 1
os._exit(code)
`;

function run($: EngineInterface, operation: 'check' | 'append', stdin?: string) {
  return $.process.run([PYTHON, '-IS', '-c', SCRIPT, operation], {
    cwd: '/',
    timeoutMs: RUN_TIMEOUT_MS,
    ...(stdin === undefined ? {} : { stdin }),
  });
}

/** The user's home folder while the marker is safe; null when it is not, or cannot be told. */
export async function readMarker($: EngineInterface): Promise<string | null> {
  const { exitCode, stdout } = await run($, 'check');
  if (exitCode !== 0) return null;
  const home: unknown = (JSON.parse(stdout) as { home?: unknown } | null)?.home;
  return typeof home === 'string' && home.startsWith('/') ? home : null;
}

/** JSON as Python's `json.dumps(..., ensure_ascii=True, separators=(",", ":"))` spells it. */
function asciiJson(record: Record<string, unknown>): string {
  return JSON.stringify(record).replace(
    /[\u007f-￿]/g,
    (unit) => `\\u${unit.charCodeAt(0).toString(16).padStart(4, '0')}`,
  );
}

function lineOf(record: Record<string, unknown>): string | null {
  const text = asciiJson(record);
  return text.length <= MAX_LINE ? text : null;
}

/**
 * The account the session works with where that is not simply Claude Code's own: that of the Claude
 * Desktop it is in, or of Claude Code's second place (docs/engines.md); null for any other session,
 * or where Claude Desktop names none; undefined when it cannot be told, which the line then does
 * not say.
 */
export type SessionDesktop = string | null | undefined;

/** Claude Code's second place, as `session_account.py` names it. */
const SECOND_PLACE = '/.claude-desktop';
/** Nobody's: listed nowhere, so a session that cannot be told is never the account's own. */
const UNKNOWN = 'unknown@claude-desktop.invalid';

function isAddress(email: unknown): email is string {
  return (
    typeof email === 'string' &&
    email.includes('@') &&
    !NOT_PRINTABLE.test(email) &&
    new TextEncoder().encode(email).length <= MAX_EMAIL
  );
}

async function sessionPlace($: EngineInterface): Promise<string | null> {
  const folder = (await $.env.get('CLAUDE_CONFIG_DIR')) ?? '';
  if (!folder.startsWith('/') || !folder.endsWith(SECOND_PLACE)) return null;
  try {
    const config = JSON.parse(await $.fs.read(`${folder}/.claude.json`)) as {
      oauthAccount?: { emailAddress?: unknown };
    } | null;
    const email = config?.oauthAccount?.emailAddress;
    return isAddress(email) ? email : UNKNOWN;
  } catch {
    return UNKNOWN;
  }
}

/** As `session_account.py` tells it from the same variables. */
export async function sessionDesktop($: EngineInterface): Promise<SessionDesktop> {
  try {
    if ((await $.env.get('CLAUDE_CODE_ENTRYPOINT')) !== 'claude-desktop') {
      return await sessionPlace($);
    }
    const email = await $.env.get('CLAUDE_CODE_USER_EMAIL');
    return isAddress(email) ? email : null;
  } catch {
    return undefined;
  }
}

/** A line of version 2 says whose session it is about, one of version 1 does not. */
function lineAbout(desktop: SessionDesktop, record: Record<string, unknown>): string | null {
  return lineOf(desktop === undefined ? { v: 1, ...record } : { v: 2, ...record, desktop });
}

function isSession(value: unknown): value is string {
  return typeof value === 'string' && value.length <= MAX_SESSION && SESSION.test(value);
}

/** An absolute path as `os.path.normpath` leaves it. */
function normalized(path: string): string {
  const lead = path.startsWith('//') && !path.startsWith('///') ? '//' : '/';
  const parts: string[] = [];
  for (const part of path.split('/')) {
    if (part === '..') parts.pop();
    else if (part !== '' && part !== '.') parts.push(part);
  }
  return lead + parts.join('/');
}

/** The last name of the folder, as `hook.py` keeps it; null for the home folder and the root. */
export function projectOf(cwd: unknown, home: string): string | null {
  if (typeof cwd !== 'string' || !cwd.startsWith('/')) return null;
  const path = normalized(cwd);
  if (path === '/' || path === normalized(home)) return null;
  const name = Array.from(path.slice(path.lastIndexOf('/') + 1))
    .filter((character) => character === ' ' || !NOT_PRINTABLE.test(character))
    .slice(0, MAX_PROJECT)
    .join('');
  return name || null;
}

function toolKind(tool: unknown): string {
  if (typeof tool !== 'string') return 'other';
  return tool.startsWith('mcp__') ? 'browsing' : (KINDS.get(tool) ?? 'other');
}

export interface LifecycleFields {
  session: unknown;
  cwd: unknown;
  tool?: unknown;
  notification?: unknown;
}

/** The line `hook.py` writes for the event, with `"src":"cm"`; null when it writes none. */
export function lifecycleLine(
  event: LifecycleEvent,
  fields: LifecycleFields,
  home: string,
  at: number,
  desktop: SessionDesktop,
): string | null {
  const { session } = fields;
  if (!isSession(session)) return null;
  let kind: string | null = null;
  if (TOOL_EVENTS.has(event)) {
    kind = toolKind(fields.tool);
  } else if (event === 'PermissionRequest') {
    kind = toolKind(fields.tool) === 'question' ? 'question' : 'permission';
  } else if (event === 'Notification') {
    kind = NOTIFICATIONS.get(fields.notification) ?? null;
    if (kind === null) return null;
  }
  return lineAbout(desktop, {
    src: 'cm',
    event,
    session,
    project: projectOf(fields.cwd, home),
    kind,
    at: Math.trunc(at),
  });
}

function categoryOf(category: unknown): string | null {
  return typeof category === 'string' && CATEGORY.test(category) ? category : null;
}

/**
 * A turn the API's safeguards ended with no fallback model left: the category the API gave when
 * it has the server's shape, null otherwise; nothing else of what the API said.
 */
export function refusedLine(
  fields: LifecycleFields,
  home: string,
  at: number,
  desktop: SessionDesktop,
  category: unknown,
): string | null {
  const { session } = fields;
  if (!isSession(session)) return null;
  return lineAbout(desktop, {
    src: 'cm',
    event: 'Refusal',
    session,
    project: projectOf(fields.cwd, home),
    category: categoryOf(category),
    at: Math.trunc(at),
  });
}

/** Claude Code switched the model by itself, as it does to retry a refused request. */
export function switchedLine(
  fields: LifecycleFields,
  home: string,
  at: number,
  desktop: SessionDesktop,
): string | null {
  const { session } = fields;
  if (!isSession(session)) return null;
  return lineAbout(desktop, {
    src: 'cm',
    event: 'AutoModelSwitch',
    session,
    project: projectOf(fields.cwd, home),
    at: Math.trunc(at),
  });
}

interface Limit {
  kind: string;
  percentUsed: number;
  resetsAt: string | null;
}

/**
 * The first 8 rate limits the daemon takes, each kind once (the first): an entry it would refuse,
 * which would cost the whole line, is left out, and a reset time it would refuse is null.
 */
function limitsOf(rateLimits: readonly unknown[]): Limit[] {
  const kept: Limit[] = [];
  for (const limit of rateLimits) {
    if (kept.length === MAX_LIMITS) break;
    if (typeof limit !== 'object' || limit === null) continue;
    const { kind, percentUsed, resetsAt } = limit as Record<string, unknown>;
    if (typeof kind !== 'string' || !LIMIT_KIND.test(kind)) continue;
    if (typeof percentUsed !== 'number' || !(percentUsed >= 0 && percentUsed <= MAX_PERCENT)) {
      continue;
    }
    if (kept.some((seen) => seen.kind === kind)) continue;
    const resets = typeof resetsAt === 'string' && RESETS_AT.test(resetsAt) ? resetsAt : null;
    kept.push({ kind, percentUsed, resetsAt: resets });
  }
  return kept;
}

/**
 * The account's rate limits as Claude Code last read them, how many main turns ended (1 at a
 * turn's end, 0 for a reading as the session starts) and what the turn cost, null when unknown.
 */
export function usageLine(
  session: unknown,
  at: number,
  rateLimits: readonly unknown[],
  requests: 0 | 1,
  costUsd: number | null,
  desktop: SessionDesktop,
): string | null {
  if (!isSession(session)) return null;
  const cost = costUsd !== null && Number.isFinite(costUsd) && costUsd >= 0 ? costUsd : null;
  return lineAbout(desktop, {
    src: 'cm',
    event: 'Usage',
    session,
    at: Math.trunc(at),
    limits: limitsOf(rateLimits),
    requests,
    costUsd: cost,
  });
}

/** This copy of the plugin, among the copies one process may load (`--plugin-dir` and managed). */
const COPY = crypto.randomUUID();

/**
 * Whether this copy writes the session's lines. Two copies in one process share its environment,
 * so the first to name itself in `CM_MONITOR_WRITER` for the session writes, and the other leaves
 * its lines unwritten. The session's id goes with the name, since a process started from this one
 * inherits the variable. Where the variable cannot be read or set, every copy writes.
 */
async function isWriter($: EngineInterface): Promise<boolean> {
  try {
    const session = await $.session.id();
    const own = `${session} ${COPY}`;
    const named = await $.env.get('CM_MONITOR_WRITER');
    if (named === own) return true;
    if (named?.startsWith(`${session} `)) return false;
    const set = await $.env.set('CM_MONITOR_WRITER', own);
    if (set.deny !== undefined) return true;
    // Two copies may name themselves at once: only another's name standing stops this one.
    const standing = await $.env.get('CM_MONITOR_WRITER');
    return standing === own || !standing?.startsWith(`${session} `);
  } catch {
    return true;
  }
}

/** Lines in the order their events came, each null once it turns out there is none to write. */
let pending: Promise<string | null>[] = [];
/** Lines asked for and not yet written or given up on, those of the batch under way included. */
let queued = 0;
let draining: Promise<void> | null = null;

/** Never fails: a batch that cannot be written is let go, and the queue goes on. */
async function drain($: EngineInterface) {
  while (pending.length > 0) {
    const batch = pending.slice(0, MAX_BATCH);
    pending = pending.slice(MAX_BATCH);
    const lines = (await Promise.all(batch)).filter((line) => line !== null);
    try {
      if (lines.length > 0 && (await isWriter($))) {
        await run($, 'append', `${lines.join('\n')}\n`);
      }
    } catch {
      // The batch is lost.
    }
    queued -= batch.length;
  }
  draining = null;
}

/**
 * Appends a line, best effort: nothing waits on it, and a line that cannot be written is lost.
 * At most `MAX_PENDING` lines wait, those held until the first look at the marker ends among
 * them; one past them is dropped.
 */
export function write($: EngineInterface, line: Promise<string | null>) {
  const kept = Promise.resolve(line).catch(() => null);
  if (queued >= MAX_PENDING) return;
  queued += 1;
  pending.push(kept);
  draining ??= drain($);
}

/** Resolves once every line asked for so far was written or given up on; never rejects. */
export function written(): Promise<void> {
  return draining ?? Promise.resolve();
}
