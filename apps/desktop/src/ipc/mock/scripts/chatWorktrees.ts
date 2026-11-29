// The worktree side of a chat tab's scripted bridge: where the tab's session is, the bridge's
// answers about the folder's repository, and the turns in which Claude enters a worktree, leaves
// it, or is kept out of the main folder.
import type { MockWorktree, MockWorktrees } from '../worktrees';
import {
  copyMockTalk,
  readMockSession,
  rememberMockCopy,
  type SaidPrompt,
  savedTalk,
} from './chatHistory';
import type { ProgramContext } from './program';
import { createWorktreeAnswers, type WorktreeCommand } from './worktreeAnswers';

/** What the scripted bridge lends this module. */
export interface ChatSession {
  send(message: unknown): void;
  /** Starts a turn and returns its id. */
  begin(): string;
  /** Plays a step of `turn` later, unless the turn was stopped by then. */
  later(turn: string, milliseconds: number, step: () => void): void;
  /** What the person said in this tab, oldest first. */
  said: readonly SaidPrompt[];
}

/** A prompt that says 「進入 worktree」 may name the worktree right after. */
const NAMED = /進入 worktree\s*([A-Za-z0-9][A-Za-z0-9._-]{0,63})/;
/** How long the CLI takes over a call. */
const ENTER_MS = 900;
const LEAVE_MS = 700;
const REFUSE_MS = 500;
const INSIDE_ALREADY =
  'From within a worktree session only the `path` form is available, and the target must be under .claude/worktrees/ of this repository.';
const NO_REPOSITORY = 'EnterWorktree needs a git repository, and this folder is not one.';
const NOT_INSIDE = 'No active worktree session to exit.';

/** The CLI's words for a command its worktree isolation refuses. */
function refusal(row: MockWorktree): string {
  return `This session is isolated in the worktree ${row.path}, but this command points git at the shared checkout ${row.root} with -C. Refusing to run it — a worktree-isolated session's git operations must target its own worktree. Run it from ${row.path} instead.`;
}

function isTurnEnd(message: unknown): boolean {
  const { type, event } = (message ?? {}) as { type?: unknown; event?: { kind?: unknown } };
  return type === 'event' && event?.kind === 'turn_end';
}

export function createChatWorktrees(
  context: ProgramContext,
  worktrees: MockWorktrees,
  session: ChatSession,
) {
  const { send } = session;
  const event = (value: unknown) => send({ type: 'event', event: value });
  const ownSession = crypto.randomUUID();
  /** Where the session is, and the directory the plugin last reported: none before its hello. */
  let cwd = context.cwd;
  let reported: string | null = null;
  let isGreeted = false;
  /** What the resumed session held before this tab; read once, before this tab adds to it. */
  let earlier: unknown[] | null = null;
  /** The subagents that work in a worktree of their own. */
  const agents = new Map<string, MockWorktree>();

  const report = () => {
    if (cwd === reported) return;
    reported = cwd;
    event({ kind: 'cwd', cwd });
  };
  const link = worktrees.openBridge((launch) => {
    if (launch.failure !== null) return;
    cwd = launch.cwd;
    // A `claude` started after the hello reports its directory as soon as it is there.
    if (isGreeted) report();
  });
  const answers = createWorktreeAnswers(context, worktrees, send, link);
  const sessionId = () => link.launch()?.resume ?? link.launch()?.sessionId ?? ownSession;

  const moveTo = (path: string) => {
    cwd = path;
    const launch = link.launch();
    if (launch) launch.cwd = path;
    report();
  };
  const conclude = (turn: string, text: string) => {
    event({ kind: 'text', turn, block: '1.0', text });
    event({ kind: 'turn_end', turn, reason: 'answer', detail: '' });
  };
  /** Ends a call with the worktree it entered or left; without one, as an error in the CLI's words. */
  const endCall = (id: string, text: string, worktree?: MockWorktree) =>
    event({
      kind: 'tool_end',
      id,
      isError: worktree === undefined,
      text,
      agent: null,
      ...(worktree ? { worktree: { path: worktree.path, branch: worktree.branch } } : {}),
    });

  /** Claude calls `EnterWorktree`: a new worktree, or by its path one the prompt names. */
  const enter = (prompt: string) => {
    const turn = session.begin();
    const call = `tool-enter-${turn}`;
    const name = NAMED.exec(prompt)?.[1] ?? null;
    const known = worktrees.list(context.cwd).find((row) => row.name === name);
    const input = known ? { path: known.path } : name === null ? {} : { name };
    event({
      kind: 'text',
      turn,
      block: '0.0',
      text: '我在獨立的 worktree 裡做，不動到主要資料夾。',
    });
    event({ kind: 'tool_start', id: call, tool: 'EnterWorktree', input, agent: null });
    session.later(turn, ENTER_MS, () => {
      const isInside = worktrees.at(cwd) !== null;
      const row = known ?? (isInside ? null : worktrees.enter(context.cwd, name));
      if (!row) {
        endCall(call, isInside ? INSIDE_ALREADY : NO_REPOSITORY);
        conclude(turn, '沒辦法進入新的 worktree，我留在原本的地方繼續。');
        return;
      }
      const words = known ? 'Switched to worktree' : 'Created worktree at';
      endCall(call, `${words} ${row.path} on branch ${row.branch}.`, row);
      moveTo(row.path);
      conclude(turn, `已經進到 worktree \`${row.name}\`，接下來的修改都留在這裡。`);
    });
  };

  /** Claude calls `ExitWorktree` and keeps the worktree. */
  const leave = () => {
    const turn = session.begin();
    const call = `tool-exit-${turn}`;
    event({
      kind: 'tool_start',
      id: call,
      tool: 'ExitWorktree',
      input: { action: 'keep' },
      agent: null,
    });
    session.later(turn, LEAVE_MS, () => {
      const row = worktrees.at(cwd);
      if (!row) {
        endCall(call, NOT_INSIDE);
        conclude(turn, '這段對話本來就不在 worktree 裡。');
        return;
      }
      endCall(
        call,
        `Exited worktree. Your work is preserved at ${row.path} on branch ${row.branch}.`,
        row,
      );
      worktrees.leave(row, sessionId());
      moveTo(context.cwd);
      conclude(turn, `已經回到主要資料夾，worktree \`${row.name}\` 和它的分支都還留著。`);
    });
  };

  /** A command aimed at the main folder is refused; the same command in the worktree runs. */
  const keepOut = (row: MockWorktree) => {
    const turn = session.begin();
    const there = `tool-main-${turn}`;
    const here = `tool-here-${turn}`;
    const check = (command: string, description: string) => ({ command, description });
    event({ kind: 'text', turn, block: '0.0', text: '我先看一下主要資料夾現在的狀態。' });
    event({
      kind: 'tool_start',
      id: there,
      tool: 'Bash',
      input: check(`git -C ${row.root} status --short`, 'Check the main folder'),
      agent: null,
    });
    session.later(turn, REFUSE_MS, () => {
      endCall(there, refusal(row));
      event({
        kind: 'tool_start',
        id: here,
        tool: 'Bash',
        input: check('git status --short', 'Check this worktree'),
        agent: null,
      });
      event({
        kind: 'tool_end',
        id: here,
        isError: false,
        text: row.changes > 0 ? ' M src/auth.rs\n M src/session.rs\n?? tests/login_timeout.rs' : '',
        agent: null,
      });
      conclude(
        turn,
        '主要資料夾的 git 指令被擋下來了：這段對話只能動這個 worktree。它自己的狀態在上面。',
      );
    });
  };

  return {
    /** The file the tab's `claude` is told to meet this bridge at. */
    rendezvous: link.rendezvous,

    /** Where the session is: the folder, or the worktree it started in or entered. */
    cwd: () => cwd,

    /** The Claude Code session the tab holds, as a task it hands out records its parent. */
    session: () => sessionId(),

    /** The model the tab's `claude` was started on, when its command line named one. */
    launchModel: () => link.launch()?.model ?? null,

    /** The effort the tab's `claude` was started at, when its command line named one. */
    launchEffort: () => link.launch()?.effort ?? null,

    /**
     * The plugin says hello, then where the session is. Neither comes when the tab's `claude`
     * failed to start.
     */
    greet(hello: object): void {
      const launch = link.launch();
      if (launch && launch.failure !== null) return;
      send({ ...hello, session: sessionId(), baseRef: launch?.baseRef ?? 'fresh' });
      isGreeted = true;
      report();
    },

    /**
     * Every line the bridge sends passes here: each turn's end saves the talk, as the CLI's file
     * would, so `--resume` reads it back; one that ends in a worktree leaves its mark there too.
     */
    sent(message: unknown): void {
      if (!isTurnEnd(message)) return;
      const id = sessionId();
      earlier ??= (id === ownSession ? null : readMockSession(id)) ?? [];
      const row = worktrees.at(cwd);
      if (row) worktrees.touch(row, id);
      rememberMockCopy(id, [...earlier, ...savedTalk(session.said)]);
    },

    /**
     * Copies the tab's talk up to the prompt `at` to fork or rewind it. The copy is saved where the
     * session is, so `--resume` of it returns to the same worktree.
     */
    copy(at: string | null): ReturnType<typeof copyMockTalk> {
      const copy = copyMockTalk(session.said, at);
      const row = worktrees.at(cwd);
      if (copy.id !== null && row) worktrees.keepCopy(copy.id, row);
      return copy;
    },

    /** Answers a worktree command of the app; false when `command` is not one. */
    answer: (command: WorktreeCommand) => answers.handle(command),

    /** Plays the turn a prompt about worktrees asks for; false when it asks for none. */
    play(prompt: string): boolean {
      const inside = worktrees.at(cwd);
      if (prompt.includes('進入 worktree')) enter(prompt);
      else if (prompt.includes('離開 worktree')) leave();
      else if (prompt.includes('主要資料夾') && inside) keepOut(inside);
      else return false;
      return true;
    },

    /** A subagent starts in a worktree of its own: its first call says where it works. */
    agentStarts(agent: string): void {
      const row = worktrees.hold(context.cwd, `agent-${crypto.randomUUID().slice(0, 8)}`);
      if (!row) return;
      agents.set(agent, row);
      event({ kind: 'agent_worktree', agent, path: row.path, branch: null });
      const call = `${agent}-write`;
      const test =
        '#[test]\nfn refreshes_before_expiry() {\n    assert!(refresh(soon()).is_ok());\n}\n';
      event({
        kind: 'tool_start',
        id: call,
        tool: 'Write',
        input: { file_path: `${row.path}/tests/token_refresh.rs`, content: test },
        agent,
      });
      event({ kind: 'tool_end', id: call, isError: false, text: 'Created', agent });
    },

    agentEnds(agent: string): void {
      const row = agents.get(agent);
      agents.delete(agent);
      if (row) worktrees.release(row);
    },

    dispose(): void {
      for (const row of agents.values()) worktrees.release(row);
      agents.clear();
      link.close();
    },
  };
}
