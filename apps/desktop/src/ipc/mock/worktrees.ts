// The git side of the mock. Every shared folder is a repository; this keeps the worktrees under
// each, the programs running in them, and which chat bridge a starting `claude` belongs to.
import { isWithin } from '@/lib/paths';
import type { ClaudeLaunch, MockBaseRef } from './claudeLaunch';
import { HOME } from './fixtures';
import { WORKTREE_SESSIONS } from './scripts/chatWorktreeHistory';

/**
 * What the shared folders are to git. `repository`: repositories, the first with three worktrees.
 * `empty`: repositories without a worktree. `notIgnored`: as `repository`, with
 * `.claude/worktrees/` showing up in `git status`. `notRepository`: plain folders.
 */
export type MockWorktreeFolder = 'repository' | 'empty' | 'notIgnored' | 'notRepository';

export interface MockWorktree {
  /** The main working tree of its repository. */
  root: string;
  path: string;
  name: string;
  branch: string | null;
  /** Lines of `git status`. */
  changes: number;
  insertions: number;
  deletions: number;
  /** Commits only its HEAD has. */
  ahead: number;
  /** When a turn last ended in it; null while it is `activeAgo` old whenever someone asks. */
  activeAt: number | null;
  activeAgo: number;
  /** Its newest saved session. */
  session: string | null;
  isLocked: boolean;
  /** Made while the mock ran: a turn that ends in it leaves work behind. */
  isNew: boolean;
}

export interface MockRepo {
  state: 'ready' | 'not_repository';
  root: string | null;
  branch: string | null;
  head: string | null;
  defaultBranch: string | null;
  isIgnored: boolean | null;
}

/** A program running in the account's Linux, known by the directory it is in. */
export interface MockProcess {
  cwd: string;
  end(): void;
}

/** A tab's `claude`. Its directory moves when Claude enters or leaves a worktree. */
export interface MockLaunch extends MockProcess {
  /** What the CLI prints in place of starting; null when it started. */
  readonly failure: string | null;
  readonly resume: string | null;
  /** The id `--session-id` started its new conversation under. */
  readonly sessionId: string | null;
  readonly baseRef: MockBaseRef | null;
  /** The model `--model` started it on. */
  readonly model: string | null;
  /** The effort `--effort` started it at. */
  readonly effort: string | null;
  /** False once it has exited, and for one that never started. */
  isRunning(): boolean;
}

/** A chat bridge's place in the mock: the file its plugin meets it at, and its `claude`. */
export interface MockBridgeLink {
  readonly rendezvous: string;
  /** The `claude` started with this rendezvous; null until one was. */
  launch(): MockLaunch | null;
  close(): void;
}

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
const MANAGED = '/.claude/worktrees/';
/** The CLI's rule for a worktree's name: segments of these characters, 64 characters in all. */
const NAME = /^(?!.{65})[A-Za-z0-9_-][A-Za-z0-9._-]*(\/[A-Za-z0-9_-][A-Za-z0-9._-]*)*$/;
/** What Claude Code calls a worktree nobody named. */
const GENERATED_NAMES = ['bright-running-fox', 'calm-drifting-otter', 'swift-humming-lark'];
const NOT_A_REPOSITORY = 'Can only use --worktree in a git repository';
const START_FAILURE =
  'Error creating worktree: Could not read the repository git config to neutralize filter drivers';
const BAD_NAME = 'Error creating worktree: invalid worktree name';
const WORK = { changes: 3, insertions: 42, deletions: 7, ahead: 2 };
const NO_WORK = { changes: 0, insertions: 0, deletions: 0, ahead: 0 };

function seed(): MockWorktree[] {
  const root = `${HOME}/Developer/app`;
  const row = (
    name: string,
    branch: string,
    work: typeof WORK,
    activeAgo: number,
    session: string | null,
  ): MockWorktree => ({
    root,
    path: `${root}${MANAGED}${name}`,
    name,
    branch,
    ...work,
    activeAt: null,
    activeAgo,
    session,
    isLocked: false,
    isNew: false,
  });
  return [
    row('fix-login', 'worktree-fix-login', WORK, 2 * MINUTE, WORKTREE_SESSIONS.fixLogin),
    row(
      'bench-cache',
      'worktree-bench-cache',
      { ...NO_WORK, ahead: 2 },
      DAY,
      WORKTREE_SESSIONS.benchCache,
    ),
    row('cm-work-12', 'cm/work/12', NO_WORK, 3 * DAY, null),
  ];
}

/** The main working tree a path under `.claude/worktrees/` belongs to, else the path itself. */
function mainTreeOf(path: string): string {
  const at = path.indexOf(MANAGED);
  return at < 0 ? path : path.slice(0, at);
}

export class MockWorktrees {
  /** Whether a turn that ends in a new worktree leaves changes and commits there. */
  leavesWork = true;
  private kind: MockWorktreeFolder = 'repository';
  private rows = seed();
  /** Repositories whose `.git/info/exclude` names `.claude/worktrees/`. */
  private readonly excluded = new Set<string>();
  /** The worktree each session saved while the mock ran lives in, by the session's id. */
  private readonly homes = new Map<string, MockWorktree>();
  private readonly processes = new Set<MockProcess>();
  private readonly bridges = new Map<
    string,
    { launch: MockLaunch | null; onLaunch: (launch: MockLaunch) => void }
  >();
  private bridgeCount = 0;
  private isStartFailDue = false;
  private isRemovalFailDue = false;

  /** `sharedFolderOf` names the shared folder a path is in: that folder is the repository. */
  constructor(private readonly sharedFolderOf: (path: string) => string | null = () => null) {}

  // ── Development switches ──

  /** Applies to every folder and to whatever is answered from now on. */
  setFolder(kind: MockWorktreeFolder): void {
    this.kind = kind;
    this.rows = kind === 'repository' || kind === 'notIgnored' ? seed() : [];
    this.excluded.clear();
    this.homes.clear();
  }

  /** The next `claude --worktree` exits with an error instead of starting. */
  failNextStart(): void {
    this.isStartFailDue = true;
  }

  /** The next removal finds a program still using the worktree. */
  failNextRemoval(): void {
    this.isRemovalFailDue = true;
  }

  /** True once after `failNextRemoval`. */
  takeRemovalFailure(): boolean {
    const isDue = this.isRemovalFailDue;
    this.isRemovalFailDue = false;
    return isDue;
  }

  // ── What git says ──

  repo(folder: string): MockRepo {
    if (this.kind === 'notRepository') {
      return {
        state: 'not_repository',
        root: null,
        branch: null,
        head: null,
        defaultBranch: null,
        isIgnored: null,
      };
    }
    const root = this.rootOf(folder);
    return {
      state: 'ready',
      root,
      branch: 'feature/login-timeout',
      head: '6ab2677',
      defaultBranch: 'main',
      isIgnored: this.kind !== 'notIgnored' || this.excluded.has(root),
    };
  }

  /** The worktrees of the repository `folder` is in, oldest first. */
  list(folder: string): MockWorktree[] {
    const root = this.rootOf(folder);
    return this.rows.filter((row) => row.root === root);
  }

  /** The worktree `path` is in. */
  at(path: string): MockWorktree | null {
    return this.rows.find((row) => isWithin(path, row.path)) ?? null;
  }

  lastActiveAt(row: MockWorktree): number {
    return row.activeAt ?? Date.now() - row.activeAgo;
  }

  /** Whether a program has its directory in the worktree. */
  isBusy(row: MockWorktree): boolean {
    return [...this.processes].some((program) => isWithin(program.cwd, row.path));
  }

  /** Writes `.claude/worktrees/` into the repository's exclude file; false outside a repository. */
  ignore(folder: string): boolean {
    if (this.kind === 'notRepository') return false;
    this.excluded.add(this.rootOf(folder));
    return true;
  }

  remove(row: MockWorktree): void {
    this.rows = this.rows.filter((other) => other !== row);
  }

  // ── What Claude Code does ──

  /**
   * The worktree `--worktree` and `EnterWorktree` work in: the one of that name, made on
   * `worktree-<name>` when there is none. Null outside a repository.
   */
  enter(folder: string, name: string | null): MockWorktree | null {
    if (this.kind === 'notRepository') return null;
    const root = this.rootOf(folder);
    const chosen = name ?? this.freeName(root);
    const existing = this.rows.find((row) => row.root === root && row.name === chosen);
    if (existing) return existing;
    const row: MockWorktree = {
      root,
      path: `${root}${MANAGED}${chosen}`,
      name: chosen,
      branch: `worktree-${chosen}`,
      ...NO_WORK,
      activeAt: Date.now(),
      activeAgo: 0,
      session: null,
      isLocked: false,
      isNew: true,
    };
    this.rows.push(row);
    return row;
  }

  /** A turn of `session` ended in the worktree. */
  touch(row: MockWorktree, session: string): void {
    row.activeAt = Date.now();
    row.session = session;
    this.homes.set(session, row);
    if (row.isNew && this.leavesWork) Object.assign(row, WORK);
  }

  /** `session` left the worktree, and its transcript went back to the folder it started in. */
  leave(row: MockWorktree, session: string): void {
    if (row.session === session) row.session = null;
    this.homes.delete(session);
  }

  /** A copy of a session, made to fork or rewind it, is saved beside it: in `row`. */
  keepCopy(copy: string, row: MockWorktree): void {
    this.homes.set(copy, row);
  }

  /** A subagent's own worktree, locked for as long as the subagent runs. Null outside a repository. */
  hold(folder: string, name: string): MockWorktree | null {
    const row = this.enter(folder, name);
    if (row) row.isLocked = true;
    return row;
  }

  /** The subagent is done: the lock goes, and the file it wrote stays. */
  release(row: MockWorktree): void {
    row.isLocked = false;
    Object.assign(row, { changes: 1, insertions: 18, deletions: 0 });
  }

  // ── Programs and bridges ──

  /** A program starts in `cwd`. */
  run(cwd: string): MockProcess {
    const program: MockProcess = { cwd, end: () => void this.processes.delete(program) };
    this.processes.add(program);
    return program;
  }

  /** A chat bridge starts; `onLaunch` hears of the `claude` that is started for it. */
  openBridge(onLaunch: (launch: MockLaunch) => void): MockBridgeLink {
    this.bridgeCount += 1;
    const rendezvous = `/mock/rendezvous-${this.bridgeCount}.json`;
    const bridge = { launch: null as MockLaunch | null, onLaunch };
    this.bridges.set(rendezvous, bridge);
    return {
      rendezvous,
      launch: () => bridge.launch,
      close: () => void this.bridges.delete(rendezvous),
    };
  }

  /** A tab starts `claude` in `folder`. Its bridge hears of it at once, before any hello. */
  launch(folder: string, asked: ClaudeLaunch): MockLaunch {
    const failure = asked.worktree ? this.refusal(asked.worktree.name) : null;
    const worktree =
      failure !== null
        ? null
        : asked.worktree
          ? this.enter(folder, asked.worktree.name)
          : this.resumed(folder, asked.resume);
    const launch: MockLaunch = {
      cwd: worktree?.path ?? folder,
      failure,
      resume: asked.resume,
      sessionId: asked.sessionId,
      baseRef: asked.baseRef,
      model: asked.model,
      effort: asked.effort,
      isRunning: () => this.processes.has(launch),
      end: () => void this.processes.delete(launch),
    };
    if (failure === null) this.processes.add(launch);
    const bridge = asked.rendezvous === null ? undefined : this.bridges.get(asked.rendezvous);
    if (bridge) {
      bridge.launch = launch;
      bridge.onLaunch(launch);
    }
    return launch;
  }

  /** The main working tree of the repository `path` is in. */
  private rootOf(path: string): string {
    return this.sharedFolderOf(path) ?? mainTreeOf(path);
  }

  /** The name Claude Code makes up for a worktree nobody named. */
  private freeName(root: string): string {
    const isTaken = (name: string) =>
      this.rows.some((row) => row.root === root && row.name === name);
    const [first = 'worktree'] = GENERATED_NAMES;
    let name = GENERATED_NAMES.find((candidate) => !isTaken(candidate));
    for (let count = 2; name === undefined; count += 1) {
      if (!isTaken(`${first}-${count}`)) name = `${first}-${count}`;
    }
    return name;
  }

  /** Why `claude --worktree <name>` does not start, in the CLI's words. */
  private refusal(name: string | null): string | null {
    if (this.kind === 'notRepository') return NOT_A_REPOSITORY;
    if (name !== null && !NAME.test(name)) return BAD_NAME;
    if (!this.isStartFailDue) return null;
    this.isStartFailDue = false;
    return START_FAILURE;
  }

  /** `claude --resume` returns a session to the worktree it lives in, if that is still there. */
  private resumed(folder: string, session: string | null): MockWorktree | null {
    if (session === null) return null;
    const rows = this.list(folder);
    const home = this.homes.get(session);
    if (home && rows.includes(home)) return home;
    return rows.find((row) => row.session === session) ?? null;
  }
}
