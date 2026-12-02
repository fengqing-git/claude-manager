// `chat.ask` for a chat tab's conversation: what its bridge answers, every line in its own shape,
// from the mock's files, git and history (`scripts/chatFiles.ts`, `worktreeAnswers.ts`,
// `historyAnswers.ts`). A question the mock's bridge has no answer for fails, as one the daemon
// could not ask.
import type { ChatAskAnswer, ChatQuestion } from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import type { MockChatSwitches } from '../chatSwitches';
import type { MockRuntime } from '../runtime';
import { createChatFiles } from '../scripts/chatFiles';
import { createHistoryAnswers } from '../scripts/historyAnswers';
import { createWorktreeAnswers } from '../scripts/worktreeAnswers';
import type { MockWorktrees } from '../worktrees';
import type { TabChat } from './tabChat';

type Line = Record<string, unknown>;

/** The bridge's lines that end an answer; the others have more after them. */
const LAST_LINES: ReadonlySet<string> = new Set([
  'files',
  'files_failed',
  'history_list',
  'history_end',
  'history_failed',
  'session_title',
  'history_image_end',
  'repo_info',
  'worktree_list',
  'worktree_status',
  'worktree_removed',
  'worktree_ignored',
  'worktree_released',
  'worktree_failed',
]);

/** How long copying the session's file takes. */
const COPY_MS = 150;

/**
 * A copy of the conversation's record up to the prompt `at`, or all of it without one, as a
 * session of its own: none when nothing came before. `prompt` is the one gone back to.
 */
function copied(tab: TabChat, at: string | null): Line {
  const said = tab.items.flatMap(({ body }) => (body.kind === 'user' ? [body] : []));
  const index = at === null ? said.length : said.findIndex((body) => body.ref === at);
  const hasPast = index > 0 || tab.earlier !== null;
  return {
    type: 'session_copied',
    id: hasPast ? crypto.randomUUID() : null,
    prompt: at === null ? '' : (said[index]?.text ?? ''),
    images: 0,
  };
}

/** A bridge's answerers, each taking a command with its request id. */
interface Answerers {
  files: ReturnType<typeof createChatFiles>;
  history: ReturnType<typeof createHistoryAnswers>;
  worktrees: ReturnType<typeof createWorktreeAnswers>;
}

export class TabAsk {
  private readonly answerers = new WeakMap<TabChat, Answerers>();
  private readonly waiting = new Map<string, { lines: Line[]; done: (lines: Line[]) => void }>();
  private count = 0;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly worktrees: MockWorktrees,
    private readonly switches: MockChatSwitches,
  ) {}

  async ask(tab: TabChat, question: ChatQuestion): Promise<ChatAskAnswer> {
    if (question.type === 'notes_member') return { replies: [] };
    if (question.type === 'copy_session') {
      await this.runtime.sleep(COPY_MS);
      return { replies: [copied(tab, question.at)] };
    }
    this.count += 1;
    const requestId = `ask-${this.count}`;
    const lines = new Promise<Line[]>((done) => {
      this.waiting.set(requestId, { lines: [], done });
    });
    const command = { ...question, requestId };
    const { files, history, worktrees } = this.answerersOf(tab);
    const isTaken = files.answer(command) || history.answer(command) || worktrees.handle(command);
    if (!isTaken) {
      this.waiting.delete(requestId);
      throw new DaemonError(
        apiError('invalid_request', 'the bridge has no answer to that', { reason: 'unsupported' }),
      );
    }
    return { replies: await lines };
  }

  private answerersOf(tab: TabChat): Answerers {
    const kept = this.answerers.get(tab);
    if (kept) return kept;
    const place = {
      cwd: tab.folder,
      schedule: (milliseconds: number, task: () => void) =>
        void this.runtime.schedule(milliseconds, task),
    };
    const send = (message: unknown) => this.heard(message as Line);
    const made: Answerers = {
      files: createChatFiles({ ...place, send, switches: this.switches }),
      history: createHistoryAnswers({ ...place, send }),
      worktrees: createWorktreeAnswers(place, this.worktrees, send, () => tab.launch.isRunning()),
    };
    this.answerers.set(tab, made);
    return made;
  }

  /** A line the bridge answered with: kept for its question, which it may end. */
  private heard(message: Line): void {
    const { requestId, ...line } = message;
    if (typeof requestId !== 'string') return;
    const waiting = this.waiting.get(requestId);
    if (!waiting) return;
    waiting.lines.push(line);
    if (!LAST_LINES.has(String(line.type))) return;
    this.waiting.delete(requestId);
    waiting.done(waiting.lines);
  }
}
