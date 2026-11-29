// Stands in for the Linux bridge of a chat tab in the browser mock and in tests: it answers the
// wire protocol (features/claudeChat/protocol.ts) with a scripted session.
import type { AttachParams } from '../../types';
import { MockChatSwitches } from '../chatSwitches';
import { MockCli } from '../cli';
import type { MockOrganization, MockOrganizationMode } from '../organization';
import type { MockWorktrees } from '../worktrees';
import { createBackgroundTurn } from './chatBackground';
import { createCardTurns, PLAN, QUESTION } from './chatCards';
import { CODE_REPLY } from './chatCodeReply';
import { CONTEXT, createDefaultTurn, USAGE } from './chatDefaultTurn';
import { createChatFiles } from './chatFiles';
import { createChatFill } from './chatFill';
import { createFindTurn } from './chatFindTurn';
import { readMockSession } from './chatHistory';
import { imageAnswer } from './chatImages';
import { createChatMcp } from './chatMcp';
import { createChatModes } from './chatModes';
import { createNotesAnswers } from './chatNotes';
import { createChatNumbers } from './chatNumbers';
import { runOrdersTurn } from './chatOrdersTurn';
import { createChatRequests } from './chatRequests';
import { createChatScripts } from './chatScripts';
import { createSubSessionTurns } from './chatSubSessions';
import { createTaskStops } from './chatTaskStops';
import { runTeamTurn } from './chatTeamTurn';
import { createChatTurns, type TurnSession } from './chatTurns';
import { createChatWorktrees } from './chatWorktrees';
import { createHistoryAnswers } from './historyAnswers';
import type { ProgramContext, ScriptProgram } from './program';

/** What the plugin says it is in its hello. */
const PLUGIN_VERSION = '0.1.6';
/** An organization's `companyAnnouncements`, as its administrator might write them. */
const ORG_ANNOUNCEMENTS = [
  [
    '公司 AI 使用規範（2026 年 11 月起適用）',
    '',
    '1. 不得把客戶個資、合約內容或尚未公開的財務資料貼給 AI。',
    '2. AI 產出的程式碼一律經過人工審查與測試才能合併，並在 PR 說明使用了 AI。',
    '3. 只能使用公司核准的模型與外掛；新工具請先向資安組申請。',
    '4. 不確定能不能用時，先問 #ai-help 頻道。',
    '5. 違反規範的使用紀錄會由資安組追蹤處理。',
    '',
    '完整規範：https://intranet.example.com/ai-policy',
  ].join('\n'),
];
/** Why Claude Code dropped a prompt a hook stopped, as `$.prompt.submit` resolves it. */
const DROPPED = 'A UserPromptSubmit hook blocked this prompt.';
/** How long a card waits for an answer in the 「卡片逾時」 turn before the terminal asks instead. */
const CARD_EXPIRES_MS = 5000;
/** How long the bridge takes to write a pasted image. */
const IMAGE_MS = 120;
const DEFAULT_MODEL = 'claude-opus-5-5';
/** The effort of a session whose command line names none: the model's own default, as hello says. */
const DEFAULT_EFFORT = 'xhigh';
const EFFORT_LEVELS = ['low', 'medium', 'high', 'xhigh', 'max'];
/** The answers the bridge takes (`DECISIONS` in bridge.py). */
const ANSWER_DECISIONS = ['allow', 'allow_session', 'deny', 'terminal'];
/** The model each alias the view may pick runs, as a turn's `step` reports it. */
const MODELS: Record<string, string> = {
  default: DEFAULT_MODEL,
  opus: DEFAULT_MODEL,
  sonnet: 'claude-sonnet-5-5',
  haiku: 'claude-haiku-5-5',
  fable: 'claude-fable-5-2',
  best: 'claude-fable-5-2',
  'claude-opus-5': 'claude-opus-5',
  'claude-sonnet-5': 'claude-sonnet-5',
  'claude-opus-4-8': 'claude-opus-4-8',
};

export function isChatBridge(params: AttachParams): boolean {
  return 'shell' in params.program && params.program.shell.argv?.[0] === 'python3';
}

const LONG_REPLY = [
  '# 第一層標題',
  '一段說明文字，裡面有 **粗體**、*斜體*、`inline_code()` 和 [連結](https://example.com)。',
  '## 第二層標題',
  '1. 第一步\n2. 第二步\n3. 第三步',
  '### 第三層標題',
  '> 引用的內容會比較淡，左邊有一條線。',
  '| 項目 | 狀態 |\n|---|---|\n| 登入 | 已修正 |\n| 付款 | 進行中 |',
  '```ts\n// Refresh before it expires\nexport async function refresh(token: Token): Promise<string> {\n  const left = token.expiresAt - Date.now();\n  if (left < 60_000) return await fetchNew("https://example.com");\n  return token.value;\n}\n```',
  '```bash\n# Run the tests\ncargo test --package auth | tee out.log\n```',
  '```json\n{"name": "auth", "retries": 3, "ok": true}\n```',
  '---',
  ...Array.from(
    { length: 24 },
    (_, index) => `第 ${index + 1} 段：讓對話夠長，才看得到捲動與跳到最新。`,
  ),
].join('\n\n');

export function createChatBridgeProgram(
  context: ProgramContext,
  organization: MockOrganization,
  worktrees: MockWorktrees,
  cli: MockCli = new MockCli(),
  switches: MockChatSwitches = new MockChatSwitches(),
): ScriptProgram {
  let turn = 0;
  let partial = '';
  let chosenEffort: string | null = null;
  let chosenModel: string | null = null;
  // What the organization made of the tab when it opened; it lasts as long as the session.
  let mode: MockOrganizationMode = 'none';
  // What the person said, under the ids a session file would give it, for going back to it.
  const said: { ref: string; text: string }[] = [];

  // A main turn's end carries its numbers, as the plugin adds them.
  const numbers = createChatNumbers(switches, (message) => send(message));
  const send = (message: unknown) => {
    const stamped = numbers.stamp(message);
    context.write(`${JSON.stringify(stamped)}\n`);
    turns.sent(stamped);
    worktree.sent(stamped);
  };
  const event = (value: unknown) => send({ type: 'event', event: value });
  /** Starts a turn and returns its id. */
  const begin = () => {
    turn += 1;
    const id = `mock-turn-${turn}`;
    event({ kind: 'turn_start', turn: id });
    event({
      kind: 'step',
      model: chosenModel ?? DEFAULT_MODEL,
      effort: chosenEffort ?? DEFAULT_EFFORT,
    });
    return id;
  };
  const turns = createChatTurns(context);
  // Where the session is, and everything else about worktrees.
  const worktree = createChatWorktrees(context, worktrees, {
    send,
    begin,
    later: turns.after,
    said,
  });
  // What the tab's `claude` shares with this bridge: its permission mode and its prompts.
  const session = cli.open(worktree.rendezvous);
  const requests = createChatRequests(context, organization, send, session);
  const images = `/home/${context.account.command}/.cache/cm/s-${crypto.randomUUID()}-images`;
  /** In the user tier the security plugin sends every prompt past the plugin, to the terminal. */
  const placeOfPrompts = () => (mode === 'userTier' ? 'terminal' : 'view');
  const turnSession: TurnSession = {
    begin,
    serial: () => turn,
    event,
    later: turns.after,
    requests,
    place: placeOfPrompts,
    cwd: worktree.cwd,
  };
  const scripts = createChatScripts(turnSession);
  const subSessions = createSubSessionTurns(turnSession, send);
  const cards = createCardTurns({ ...turnSession, cli: session });
  const { run } = createDefaultTurn(turnSession);
  const findTurn = createFindTurn(turnSession);
  const tasks = createTaskStops({ event, schedule: context.schedule });
  const mcp = createChatMcp({ event, schedule: context.schedule });
  const backgroundTurn = createBackgroundTurn({
    begin,
    serial: () => turn,
    event,
    schedule: context.schedule,
    cwd: worktree.cwd,
    agentStarts: worktree.agentStarts,
    agentEnds: worktree.agentEnds,
    tasks,
  });
  const history = createHistoryAnswers({ send, schedule: context.schedule });
  const notes = createNotesAnswers({
    user: context.account.command,
    send,
    schedule: context.schedule,
  });
  // The second batch's commands, each answered by a module of its own.
  const files = createChatFiles({ send, schedule: context.schedule, switches });
  const fill = createChatFill({ event, schedule: context.schedule, cli: session, switches });
  const modes = createChatModes({
    event,
    schedule: context.schedule,
    account: context.account.command,
    cwd: worktree.cwd,
    cli,
    claude: session,
    switches,
  });

  const failingTurn = () => {
    const id = begin();
    event({
      kind: 'tool_start',
      id: 'tool-a',
      tool: 'Bash',
      input: { command: 'cargo build', description: 'Build the project' },
      agent: null,
    });
    event({
      kind: 'tool_end',
      id: 'tool-a',
      isError: true,
      text: 'error[E0308]: mismatched types',
      agent: null,
    });
    event({
      kind: 'tool_start',
      id: 'tool-b',
      tool: 'Read',
      input: { file_path: `${worktree.cwd()}/a.rs` },
      agent: null,
    });
    event({ kind: 'tool_end', id: 'tool-b', isError: false, text: 'fn main() {}', agent: null });
    event({
      kind: 'tool_start',
      id: 'tool-c',
      tool: 'Write',
      input: { file_path: `${worktree.cwd()}/b.rs`, content: 'fn a() {}\nfn b() {}\n' },
      agent: null,
    });
    event({ kind: 'tool_end', id: 'tool-c', isError: false, text: 'Created', agent: null });
    event({ kind: 'turn_end', turn: id, reason: 'error', detail: 'API Error: 529 overloaded' });
  };

  const longReply = (text: string) => {
    turn += 1;
    const id = `mock-turn-${turn}`;
    event({ kind: 'turn_start', turn: id });
    event({ kind: 'text', turn: id, block: '0.0', text });
    event({ kind: 'tokens', output: 12480 });
    event({ kind: 'turn_end', turn: id, reason: 'answer', detail: '' });
  };

  /** What the leader says when its tasks' news comes in: a short answer, like Claude's. */
  const teamUpdateReply = (text: string) => {
    turn += 1;
    const id = `mock-turn-${turn}`;
    const reply = text.includes('sent you a message')
      ? '收到協作對象的問題。先不加密碼強度提示，這次只修欄位錯誤；完成後我再看要不要另外派工。'
      : '收到，協作對象已經完成。我先看看它的分支與報告，確認沒問題再合併。';
    event({ kind: 'turn_start', turn: id });
    event({ kind: 'text', turn: id, block: '0.0', text: reply });
    event({ kind: 'tokens', output: 96 });
    event({ kind: 'turn_end', turn: id, reason: 'answer', detail: '' });
  };

  /** A leader's turn through the mock team: a stop drops the steps it has still to play. */
  const teamTurn = () => {
    turn += 1;
    const id = `mock-turn-${turn}`;
    const schedule = (milliseconds: number, step: () => void) =>
      turns.after(id, milliseconds, step);
    runTeamTurn({ ...context, schedule }, event, id);
  };

  /** A main account's turn with work orders: the queue, a review, a send-back, a refusal. */
  const ordersTurn = () => {
    turn += 1;
    const id = `mock-turn-${turn}`;
    const schedule = (milliseconds: number, step: () => void) =>
      turns.after(id, milliseconds, step);
    runOrdersTurn({ ...context, schedule }, event, id, worktree.session());
  };

  /** Plays the turn a prompt asks for: a script word's, or else the default one. */
  const play = (text: string) => {
    // Its closing note names the team tools, which would start the tools script.
    if (text.startsWith('[Collaboration update]')) return teamUpdateReply(text);
    if (subSessions.play(text) || scripts.play(text) || worktree.play(text)) return;
    if (text.includes('錯誤')) failingTurn();
    else if (text.includes('尋找') || /\bfind\b/i.test(text)) findTurn();
    else if (text.includes('背景') || /background/i.test(text)) backgroundTurn();
    else if (text.includes('工單') || /work orders/i.test(text)) ordersTurn();
    else if (text.includes('派工')) teamTurn();
    else if (text.includes('排版')) longReply(LONG_REPLY);
    else if (text.includes('程式碼')) longReply(CODE_REPLY);
    else if (mode === 'seated' && text.includes('拒絕')) run('denied');
    else if (mode === 'seated' && text.includes('確認')) {
      cards.ask(text.includes('計畫') ? PLAN : QUESTION, 'ask');
    } else if (text.includes('卡片逾時') || /\bcard timeout\b/i.test(text)) {
      cards.ask(QUESTION, undefined, CARD_EXPIRES_MS);
    } else if (text.includes('問題')) cards.ask(QUESTION);
    else if (text.includes('計畫')) cards.ask(PLAN);
    else run();
  };

  /** A prompt entered the session: kept under the id a session file gives it, then played. */
  const enter = (text: string) => {
    if (!text.startsWith('/')) {
      const ref = crypto.randomUUID();
      said.push({ ref, text });
      context.schedule(60, () => event({ kind: 'user_ref', ref, text }));
    }
    play(text);
  };

  /** The plugin hands Claude Code a prompt (`submit`), which may drop it before any turn starts. */
  const submit = (text: string) => {
    if (cli.takeSubmitFailure()) {
      context.schedule(60, () => event({ kind: 'notice', code: 'submit_failed', detail: DROPPED }));
      return;
    }
    if (!text.startsWith('/')) session.submitted(text);
    enter(text);
  };

  // A prompt entered in the terminal's box, as the view enters every message, reaches the view as
  // the plugin reports it. One a hook drops starts no turn, and the plugin hears nothing of it.
  const stopHearingTyped = session.onTyped(({ text, images: count }) => {
    if (cli.takeSubmitFailure()) return;
    event({ kind: 'user', text, origin: 'composer', images: count });
    enter(text);
  });

  /** The session starts on `--model`, the default when its command line names none. */
  const startModel = () => {
    const launched = worktree.launchModel();
    chosenModel = launched === null ? null : (MODELS[launched] ?? launched);
    return chosenModel ?? DEFAULT_MODEL;
  };

  /** `/model` between turns: an alias the CLI knows moves the session, any other is refused. */
  const switchModel = (requestId: string, asked: string) => {
    const model = MODELS[asked] ?? null;
    // A conversation with turns behind it has the old model's cache warm, which a switch lets go.
    const isCacheWarm = model !== null && model !== (chosenModel ?? DEFAULT_MODEL) && turn > 0;
    if (model !== null) chosenModel = model;
    const now = chosenModel ?? DEFAULT_MODEL;
    context.schedule(120, () => {
      if (model !== null) event({ kind: 'model', requestId: null, model: now, text: '' });
      event({
        kind: 'model',
        requestId,
        model: now,
        text:
          model === null
            ? `API error: 404 model ${asked} not found · model not changed`
            : `Set model to \`${asked}\` and saved as your default for new sessions`,
        ...(isCacheWarm ? { isCacheWarm: true } : {}),
      });
    });
  };

  /** The session starts at `--effort`, the model's default when its command line names none. */
  const startEffort = () => {
    chosenEffort = worktree.launchEffort();
    return chosenEffort ?? DEFAULT_EFFORT;
  };

  /**
   * `/effort` between turns: a level it knows is set, kept for new sessions but for max, as the CLI
   * says; any other is turned down.
   */
  const switchEffort = (requestId: string, asked: string) => {
    const isLevel = EFFORT_LEVELS.includes(asked);
    if (isLevel) chosenEffort = asked;
    const scope = asked === 'max' ? 'this session only' : 'saved as your default for new sessions';
    context.schedule(120, () => {
      if (isLevel) event({ kind: 'effort', requestId: null, level: asked, text: '' });
      event({
        kind: 'effort',
        requestId,
        level: isLevel ? asked : null,
        text: isLevel
          ? `Set effort level to ${asked} (${scope})`
          : `Unknown option: ${asked}. Options: ${EFFORT_LEVELS.join(', ')}, auto`,
      });
    });
  };

  /**
   * As the bridge does, an answer it takes to an open request is told back (`answered`), so that
   * its log, replayed to a window that comes back, shows the request settled.
   */
  const tellAnswered = (command: { id?: string; decision?: string; label?: unknown }) => {
    const id = command.id ?? '';
    const { decision } = command;
    if (decision === undefined || !ANSWER_DECISIONS.includes(decision)) return;
    if (!subSessions.isOpen(id) && !requests.isOpen(id)) return;
    const label = typeof command.label === 'string' && command.label !== '' ? command.label : null;
    send({ type: 'answered', id, decision, ...(label ? { label } : {}) });
  };

  /** A stop ends whatever turn runs; what it still meant to do is dropped. */
  const abort = () => {
    const stopped = turns.stop();
    requests.abort(stopped);
    subSessions.abort(stopped);
    for (const id of stopped) event({ kind: 'turn_end', turn: id, reason: 'aborted', detail: '' });
  };

  const handle = (line: string) => {
    const command = JSON.parse(line) as {
      type: string;
      decision?: string;
      level?: string;
      model?: string | null;
      text?: string;
      message?: string;
      isOn?: boolean;
      requestId?: string;
      id?: string;
      answers?: Record<string, unknown>;
      index?: number;
      view?: string;
      suggestion?: unknown;
      ext?: unknown;
      data?: unknown;
      claim?: unknown;
      label?: unknown;
    };
    if (worktree.answer(command) || history.answer(command)) return;
    if (files.answer(command) || fill.answer(command) || notes.answer(command)) return;
    if (tasks.answer(command) || modes.answer(command) || mcp.answer(command)) return;
    if (command.type === 'submit') {
      submit(typeof command.text === 'string' ? command.text : '');
    } else if (command.type === 'switch_effort' && typeof command.requestId === 'string') {
      switchEffort(command.requestId, command.level ?? '');
    } else if (command.type === 'switch_model' && typeof command.requestId === 'string') {
      switchModel(command.requestId, typeof command.model === 'string' ? command.model : '');
    } else if (command.type === 'set_ultracode') {
      const isOn = command.isOn === true;
      const stays = `Effort stays ${chosenEffort ?? DEFAULT_EFFORT}.`;
      context.schedule(150, () =>
        event({
          kind: 'ultracode',
          isOn,
          text: isOn
            ? `Ultracode on (this session only): dynamic workflows on every task. ${stays}`
            : `Ultracode off. ${stays}`,
        }),
      );
    } else if (command.type === 'init') {
      mode = organization.mode;
      send({
        type: 'ready',
        // An organization that seats the plugin loads it itself, from its own directory.
        pluginDir: mode === 'seated' ? null : '/mock/plugin',
        rendezvous: worktree.rendezvous,
        cli: '2.1.325',
        marketplace: organization.installMarketplace(context.account.command),
        // As the bridge looks: the CLI already wrote the conversation the tab means to start.
        ...(typeof command.claim === 'string' && readMockSession(command.claim) !== null
          ? { claimed: true }
          : {}),
      });
      context.schedule(400, () =>
        worktree.greet({
          type: 'hello',
          protocol: 2,
          cli: '2.1.325',
          model: startModel(),
          effort: startEffort(),
          plugin: PLUGIN_VERSION,
          tier: mode === 'seated' ? 'prepend' : 'user',
          managed: mode !== 'none',
        }),
      );
      // The plugin reads the organization's announcements right after its hello.
      if (mode !== 'none') {
        context.schedule(450, () =>
          event({
            kind: 'company_announcements',
            texts: ORG_ANNOUNCEMENTS,
            isFromOrganization: true,
          }),
        );
      }
    } else if (command.type === 'usage') {
      event(USAGE);
    } else if (command.type === 'context') {
      event(CONTEXT);
    } else if (command.type === 'list_models') {
      event({ kind: 'models', options: ['default', 'sonnet', 'opus', 'haiku', 'fable', 'best'] });
    } else if (command.type === 'list_commands') {
      event({
        kind: 'commands',
        list: [
          { name: 'compact', description: 'Clear conversation history but keep a summary' },
          { name: 'context', description: 'Show how the context window is used' },
          { name: 'cost', description: 'Show this session’s cost' },
        ],
      });
    } else if (command.type === 'copy_session') {
      const { requestId, at } = command as { requestId?: string; at?: string | null };
      const copy = worktree.copy(at ?? null);
      context.schedule(150, () => send({ type: 'session_copied', requestId, ...copy, images: 0 }));
    } else if (command.type === 'read_task_output') {
      event({
        kind: 'task_output',
        task: (command as { task?: string }).task,
        text: `running 42 tests\ntest auth::refresh ... ok\ntest auth::expired ... ok\n`,
      });
    } else if (command.type === 'answer') {
      tellAnswered(command);
      if (subSessions.answer(command)) return;
      requests.answer(command.id ?? '', command.decision, command.message, command.suggestion);
    } else if (command.type === 'view') {
      requests.show(command.view === 'terminal' ? 'terminal' : 'chat');
    } else if (command.type === 'abort') {
      abort();
    } else if (command.type === 'image') {
      const answer = imageAnswer(command, images);
      context.schedule(IMAGE_MS, () => send(answer));
    }
  };

  return {
    start() {},
    input(text) {
      partial += text;
      const lines = partial.split('\n');
      partial = lines.pop() ?? '';
      for (const line of lines) handle(line);
    },
    resize() {},
    dispose() {
      stopHearingTyped();
      requests.dispose();
      worktree.dispose();
      modes.dispose();
      numbers.dispose();
      cli.close(worktree.rendezvous);
    },
  };
}
