// Scripted turns for sub-sessions, as the plugin's tools make them (plugin/hooks/sessions.ts): a
// start goes to the view as a card, or starts at once when the person asked for it; a list or a
// message is answered by the app without a card. The turn goes on with what the app answered.
// The sub-session works its task without asking anything, a parent's message gets a short reply,
// and a report the app hands back is acknowledged.
import { REPORT_HEAD } from '@/features/claudeChat/subSession/subSessionModel';
import type { TurnSession } from './chatTurns';

/** What a prompt starts with to play each turn here. */
export const SUB_SESSION_WORDS = {
  asked: '直接開子對話',
  card: '開子對話',
  list: '列出子對話',
  message: '傳給子對話',
} as const;

export const SUB_SESSION_TASK = {
  title: '修好登入 token 過期',
  prompt:
    'src/auth.rs 的 token 在過期前沒有刷新，使用者每小時會被登出一次。\n\n' +
    '1. 找出 refresh 沒有觸發的原因\n2. 修正並補上測試\n3. 跑 cargo test，回報結果',
  context:
    '先讀這些：\n\n- `CLAUDE.md`：回覆用台灣繁體中文，程式碼註解用英文\n' +
    '- 記憶 `auth-refresh.md`：token 更新流程與上次的調查\n\n' +
    '環境：Rust 1.99，在 `crates/auth` 執行 `cargo test`；測試帳號只能用 Demo。\n\n' +
    '規則：不要 commit 或 push；子代理同時最多 2 個。',
};
const TASK = SUB_SESSION_TASK;
const MESSAGE_HEAD = '[Message from the conversation that started this one';
const WORK_REPLY =
  '修好了。`refresh()` 原本在 token 過期**之後**才觸發，現在改成過期前 60 秒更新。\n\n' +
  '- 修改 `src/auth.rs` 的 `refresh()`\n- 新增兩個測試：即將過期、已經過期\n\n' +
  '`cargo test` 42 項全部通過。';

interface Answer {
  decision?: string;
  answers?: Record<string, unknown>;
  message?: string;
}

interface Waiting {
  turn: string;
  settle(answer: Answer): void;
}

export interface SubSessionTurns {
  /** Plays the turn a prompt asks for; false when it is none of these. */
  play(text: string): boolean;
  /** The view's answer to one of these; false when it names none. */
  answer(command: { type: string; id?: string } & Answer): boolean;
  /** Whether request `id` is one of these, waiting for its answer. */
  isOpen(id: string): boolean;
  /** The turns stopped: their requests go, and their cards with them. */
  abort(turns: readonly string[]): void;
}

export function createSubSessionTurns(
  session: TurnSession,
  send: (message: unknown) => void,
): SubSessionTurns {
  const { event } = session;
  const waiting = new Map<string, Waiting>();
  let lastStarted: string | null = null;

  const say = (turn: string, text: string, block = '0.0') =>
    event({ kind: 'text', turn, block, text });
  const end = (turn: string) => event({ kind: 'turn_end', turn, reason: 'answer', detail: '' });

  /** Puts a request to the view, as the plugin's call does, and goes on once it is answered. */
  const ask = (
    turn: string,
    kind: string,
    tool: string,
    input: unknown,
    then: Waiting['settle'],
  ) => {
    const id = `sub-${session.serial()}-${waiting.size + 1}`;
    waiting.set(id, { turn, settle: then });
    session.later(turn, 120, () =>
      send({ type: 'permission', id, kind, tool, input, canRemember: false, suggestions: [] }),
    );
  };

  const start = (isAsked: boolean) => {
    const turn = session.begin();
    say(turn, '這件事適合另開一段對話處理，我開一個子對話來做。');
    const input = { ...TASK, worktree: false, folder: null, isAsked };
    ask(turn, 'session', 'mcp__cm__start_session', input, (answer) => {
      const said = answer.answers ?? {};
      if (answer.decision === 'allow' && said.outcome === 'started') {
        lastStarted = typeof said.id === 'string' ? said.id : null;
        const notes = typeof said.notes === 'string' ? `共用筆記在 \`${said.notes}\`。` : '';
        say(turn, `子對話「${TASK.title}」已經開始，它完成後會回報到這裡。${notes}`, '1.0');
      } else if (said.outcome === 'skipped') {
        say(turn, '好，不開子對話。需要的話我可以在這裡直接處理。', '1.0');
      } else {
        say(turn, `子對話沒有開成：${answer.message ?? '原因不明'}`, '1.0');
      }
      end(turn);
    });
  };

  const list = () => {
    const turn = session.begin();
    ask(turn, 'sessions', 'mcp__cm__list_sessions', {}, (answer) => {
      const rows = Array.isArray(answer.answers?.sessions) ? answer.answers.sessions : [];
      const lines = rows.map((row) => {
        const { id, title, status } = row as Record<string, unknown>;
        return `- ${String(id)}：${String(title)}（${String(status)}）`;
      });
      const notes = answer.answers?.notes;
      const where = typeof notes === 'string' ? `\n\n共用筆記：\`${notes}\`` : '';
      say(
        turn,
        `${lines.length > 0 ? `目前的子對話：\n\n${lines.join('\n')}` : '目前沒有子對話。'}${where}`,
      );
      end(turn);
    });
  };

  /** A message to the sub-session the prompt names after the words, else the one started last. */
  const message = (named: string | null) => {
    const turn = session.begin();
    const target = named ?? lastStarted;
    if (!target) {
      say(turn, '這段對話還沒有開過子對話。');
      end(turn);
      return;
    }
    const input = { session: target, message: '也請一併檢查 refresh token 被撤銷的情況。' };
    ask(turn, 'session_message', 'mcp__cm__send_to_session', input, (answer) => {
      say(
        turn,
        answer.decision === 'allow'
          ? '已經把補充說明傳給子對話。'
          : `沒有傳出去：${answer.message ?? '原因不明'}`,
      );
      end(turn);
    });
  };

  /** The sub-session's own task: read, edit, test, and a summary, asking nothing. */
  const work = () => {
    const turn = session.begin();
    const cwd = session.cwd();
    session.later(turn, 200, () => {
      say(turn, '我先看看 token 更新的流程。');
      const read = { file_path: `${cwd}/src/auth.rs` };
      event({ kind: 'tool_start', id: `sub-read-${turn}`, tool: 'Read', input: read, agent: null });
      event({
        kind: 'tool_end',
        id: `sub-read-${turn}`,
        isError: false,
        text: 'fn refresh()',
        agent: null,
      });
    });
    session.later(turn, 900, () => {
      const test = { command: 'cargo test', description: 'Run the tests' };
      event({ kind: 'tool_start', id: `sub-test-${turn}`, tool: 'Bash', input: test, agent: null });
      event({
        kind: 'tool_end',
        id: `sub-test-${turn}`,
        isError: false,
        text: 'test result: ok. 42 passed',
        agent: null,
      });
    });
    session.later(turn, 1600, () => {
      say(turn, WORK_REPLY, '1.0');
      end(turn);
    });
  };

  const reply = () => {
    const turn = session.begin();
    session.later(turn, 300, () => {
      say(turn, '好，撤銷的情況也一起處理：refresh token 被撤銷時改成直接登出，並補了一個測試。');
      end(turn);
    });
  };

  const acknowledge = () => {
    const turn = session.begin();
    session.later(turn, 300, () => {
      say(turn, '收到子對話的回報。登入的問題已經修好，測試也通過了，我們繼續下一步。');
      end(turn);
    });
  };

  return {
    play(text) {
      // The words typed in Simplified Chinese count as well.
      const said = text
        .trimStart()
        .replace(/^直接开子对话/, SUB_SESSION_WORDS.asked)
        .replace(/^开子对话/, SUB_SESSION_WORDS.card)
        .replace(/^列出子对话/, SUB_SESSION_WORDS.list)
        .replace(/^传给子对话/, SUB_SESSION_WORDS.message);
      if (said.startsWith(REPORT_HEAD)) acknowledge();
      else if (said.startsWith(TASK.title)) work();
      else if (said.startsWith(MESSAGE_HEAD)) reply();
      else if (said.startsWith(SUB_SESSION_WORDS.asked)) start(true);
      else if (said.startsWith(SUB_SESSION_WORDS.card)) start(false);
      else if (said.startsWith(SUB_SESSION_WORDS.list)) list();
      else if (said.startsWith(SUB_SESSION_WORDS.message)) {
        message(said.slice(SUB_SESSION_WORDS.message.length).trim() || null);
      } else return false;
      return true;
    },

    answer(command) {
      const entry = command.id ? waiting.get(command.id) : undefined;
      if (!entry || !command.id) return false;
      waiting.delete(command.id);
      entry.settle(command);
      return true;
    },

    isOpen: (id) => waiting.has(id),

    abort(turns) {
      for (const [id, entry] of waiting) {
        if (!turns.includes(entry.turn)) continue;
        waiting.delete(id);
        send({ type: 'permission_cancel', id, reason: 'aborted' });
      }
    },
  };
}
