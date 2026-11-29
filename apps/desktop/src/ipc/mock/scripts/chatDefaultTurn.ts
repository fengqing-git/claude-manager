// The turn a prompt without a script word plays: it reads, searches, sends a subagent off, edits,
// works up to a command it needs permission for, and answers once the person has said.
import { DECLINED } from './chatRequests';
import type { TurnSession } from './chatTurns';

export const USAGE = {
  kind: 'usage',
  context: { tokens: 42_800, window: 1_000_000, percent: 4 },
  rateLimits: [
    { kind: 'five_hour', percentUsed: 19, resetsAt: '2026-11-04T15:40:00.000Z' },
    { kind: 'seven_day', percentUsed: 62, resetsAt: '2026-11-07T11:00:00.000Z' },
  ],
  cost: { usd: 0.42 },
};

/** What `/context` reports of the session's context window. */
export const CONTEXT = {
  kind: 'context',
  model: 'claude-opus-5-5',
  total: 42_800,
  max: 1_000_000,
  percent: 4,
  categories: [
    { name: 'System prompt', tokens: 8_200, kind: 'used' },
    { name: 'System tools', tokens: 21_400, kind: 'used' },
    { name: 'Memory files', tokens: 3_100, kind: 'used' },
    { name: 'Messages', tokens: 10_100, kind: 'used' },
    { name: 'Free space', tokens: 924_200, kind: 'free' },
    { name: 'Autocompact buffer', tokens: 33_000, kind: 'buffer' },
  ],
};

const REPLY = [
  '登入失敗是因為 **token 過期**後沒有更新。我查了 `auth.rs`，修正方式如下：\n\n',
  '```rust\nif token.is_expired() {\n    token = refresh(token).await?;\n}\n```\n\n',
  '- 到期前 60 秒就先更新\n- 更新失敗時回到登入畫面\n',
];

const TEST_COMMAND = { command: 'cargo test --package auth', description: 'Run the tests' };
/** The next prompt Claude Code suggests after the answer, and how long it takes to. */
export const NEXT_PROMPT = '幫 token 更新失敗的情況補上測試';
const SUGGESTION_MS = 200;

/** The CLI offers to let the command through from now on, in the project's own settings. */
export const TEST_SUGGESTIONS = [
  {
    type: 'addRules',
    rules: [{ toolName: 'Bash', ruleContent: 'cargo test:*' }],
    behavior: 'allow',
    destination: 'localSettings',
  },
];

export function createDefaultTurn(session: TurnSession) {
  const { event, later } = session;

  const finish = (id: string, allowed: boolean, reason?: string) => {
    event({
      kind: 'tool_end',
      id: 'tool-test',
      isError: !allowed,
      text: allowed ? 'test result: ok. 42 passed; 0 failed' : (reason ?? DECLINED),
      agent: null,
    });
    event({
      kind: 'plan',
      items: [
        { content: '找出登入失敗的原因', status: 'completed' },
        { content: '修正 token 更新邏輯', status: 'completed' },
        { content: '執行測試', status: 'in_progress' },
      ],
    });
    REPLY.forEach((text, index) => {
      later(id, 150 + index * 180, () => event({ kind: 'text', turn: id, block: '1.0', text }));
    });
    later(id, 150 + REPLY.length * 180, () => {
      event({ kind: 'turn_end', turn: id, reason: 'answer', detail: '' });
    });
    // Claude Code guesses the next prompt with a short request of its own once the turn is over.
    later(id, 150 + REPLY.length * 180 + SUGGESTION_MS, () => {
      event({ kind: 'suggestion', text: NEXT_PROMPT });
    });
  };

  /** Works up to a command it needs permission for; `beneath` is what the organization says to it. */
  const run = (beneath?: 'denied') => {
    const id = session.begin();
    const request = String(session.serial());
    later(id, 200, () => {
      event({
        kind: 'thinking',
        turn: id,
        block: '0.0',
        text: '使用者說登入失敗，先看 auth.rs 的 token 更新邏輯。',
      });
      event({ kind: 'text', turn: id, block: '0.1', text: '我先看看這個問題。' });
      event({
        kind: 'plan',
        items: [
          { content: '找出登入失敗的原因', status: 'completed' },
          { content: '修正 token 更新邏輯', status: 'in_progress' },
          { content: '執行測試', status: 'pending' },
        ],
      });
      event({
        kind: 'tool_start',
        id: 'tool-read',
        tool: 'Read',
        input: { file_path: `${session.cwd()}/src/auth.rs` },
        agent: null,
      });
      event({
        kind: 'tool_start',
        id: 'tool-grep',
        tool: 'Grep',
        input: { pattern: 'refresh_token' },
        agent: null,
      });
      event({ kind: 'tool_end', id: 'tool-grep', isError: false, text: '3 matches', agent: null });
      event({
        kind: 'tool_start',
        id: 'tool-agent',
        tool: 'Agent',
        input: { description: '找出所有 token 用法', prompt: '…' },
        agent: null,
      });
      event({
        kind: 'agent_start',
        tool: 'tool-agent',
        agent: 'agent-1',
        description: '找出所有 token 用法',
        type: 'Explore',
        isBackground: false,
      });
      event({ kind: 'agent_step', agent: 'agent-1', model: 'claude-haiku-5-5', effort: null });
      event({
        kind: 'tool_start',
        id: 'nested-1',
        tool: 'Grep',
        input: { pattern: 'refresh_token' },
        agent: 'agent-1',
      });
    });
    later(id, 500, () => {
      event({ kind: 'tokens', output: 1840 });
      event({
        kind: 'tool_end',
        id: 'tool-read',
        isError: false,
        text: 'pub fn refresh() {…}',
        agent: null,
      });
      event({
        kind: 'tool_end',
        id: 'nested-1',
        isError: false,
        text: '3 matches',
        agent: 'agent-1',
      });
      event({ kind: 'agent_end', agent: 'agent-1', reason: 'answer', answer: 'Found 3 uses.' });
      event({
        kind: 'tool_end',
        id: 'tool-agent',
        isError: false,
        text: 'Found 3 uses.',
        agent: null,
      });
      event(USAGE);
      event({
        kind: 'tool_start',
        id: 'tool-edit',
        tool: 'Edit',
        input: {
          file_path: `${session.cwd()}/src/auth.rs`,
          old_string: 'if token.is_expired() {\n    return Err(Expired);\n}\n',
          new_string: 'if token.is_expired() {\n    token = refresh(token).await?;\n}\n',
        },
        agent: null,
      });
      event({ kind: 'tool_end', id: 'tool-edit', isError: false, text: 'Updated', agent: null });
      event({
        kind: 'tool_start',
        id: 'tool-test',
        tool: 'Bash',
        input: TEST_COMMAND,
        agent: null,
      });
      session.requests.open(
        {
          id: request,
          turn: id,
          kind: 'permission',
          tool: 'Bash',
          input: TEST_COMMAND,
          canRemember: true,
          suggestions: TEST_SUGGESTIONS,
          notice: 'Claude needs your permission to use Bash',
          place: session.place(),
          beneath,
        },
        (isAllowed, reason) => finish(id, isAllowed, reason),
      );
    });
  };

  return { run };
}
