// The turn that starts work in the background, as a real session sends it: calls that only start
// the work, and later each task's own word, unless the person stopped the task by then.
import type { TaskStops } from './chatTaskStops';

const TEST_COMMAND = 'cargo test --workspace --no-fail-fast';
const TEST_OUTPUT = 'running 42 tests\ntest auth::refresh ... ok\ntest auth::expired ... ok\n';
const BUILD_OUTPUT = '> app@0.1.0 build\n> tsc && vite build\n';
const WATCH_COMMAND = 'pnpm build --watch 2>&1 | grep --line-buffered -E "error|built in"';

/** What the scripted bridge lends the background turn. */
export interface BackgroundSession {
  /** Starts a turn and returns its id. */
  begin(): string;
  /** The number of the turn that runs. */
  serial(): number;
  event(value: unknown): void;
  /** Plays something after `milliseconds`, whether or not a turn still runs then. */
  schedule(milliseconds: number, task: () => void): void;
  cwd(): string;
  /** A subagent starts, or ends, in a worktree of its own. */
  agentStarts(agent: string): void;
  agentEnds(agent: string): void;
  /** What runs in the background, which the person may stop. */
  tasks: TaskStops;
}

export function createBackgroundTurn(session: BackgroundSession) {
  const { event, tasks } = session;

  /**
   * A background subagent as a real session announces it: the call, the spawn, its first step.
   * `isolation` is what the call asks for: a worktree of the subagent's own.
   */
  const launchAgent = (
    key: string,
    description: string,
    type: string,
    run: { model: string; effort: string | null },
    isolation?: 'worktree',
  ) => {
    const call = `tool-agent-${key}`;
    const agent = `agent-${key}`;
    const input = { description, prompt: '…', run_in_background: true, isolation };
    event({ kind: 'tool_start', id: call, tool: 'Agent', input, agent: null });
    event({ kind: 'agent_start', tool: call, agent, description, type, isBackground: true });
    event({ kind: 'agent_step', agent, ...run });
    event({
      kind: 'tool_end',
      id: call,
      isError: false,
      text: 'Async agent launched successfully.',
      agent: null,
      task: { id: agent, name: '' },
    });
    // A subagent stopped in a worktree of its own lets go of it, as one that ends does.
    const onStopped = isolation ? () => session.agentEnds(agent) : undefined;
    tasks.started(agent, { kind: 'agent', tool: call, title: description, onStopped });
    return agent;
  };

  /** A command or monitor whose call returns at once, while it goes on in the background. */
  const launchCommand = (
    call: string,
    task: string,
    launch: { tool: 'Bash' | 'Monitor'; input: Record<string, unknown>; text: string },
    output?: string,
  ) => {
    const { tool, input, text } = launch;
    event({ kind: 'tool_start', id: call, tool, input, agent: null });
    event({
      kind: 'tool_end',
      id: call,
      isError: false,
      text,
      agent: null,
      task: { id: task, name: '' },
    });
    const kind = tool === 'Monitor' ? 'monitor' : 'shell';
    tasks.started(task, { kind, tool: call, title: String(input.description), output });
  };

  return function backgroundTurn() {
    const id = session.begin();
    const turn = session.serial();
    event({ kind: 'text', turn: id, block: '0.0', text: '我把這幾件事放到背景去做。' });
    const agentId = launchAgent(`bg-${turn}`, '找出所有 token 用法', 'Explore', {
      model: 'claude-haiku-5-5',
      effort: null,
    });
    const reviewId = launchAgent(
      `review-${turn}`,
      '審查 auth 模組的錯誤處理、重試與逾時邏輯，確認沒有遺漏的邊界情況',
      'general-purpose',
      { model: 'claude-opus-5-5', effort: 'xhigh' },
    );
    const testsId = launchAgent(
      `tests-${turn}`,
      '補上 token 更新的測試',
      'general-purpose',
      { model: 'claude-sonnet-5-5', effort: 'high' },
      'worktree',
    );
    const toolShell = `tool-shell-bg-${turn}`;
    const shellId = `shell-bg-${turn}`;
    launchCommand(
      toolShell,
      shellId,
      {
        tool: 'Bash',
        input: { command: TEST_COMMAND, description: '跑完整測試', run_in_background: true },
        text: `Command running in background with ID: ${shellId}.`,
      },
      TEST_OUTPUT,
    );
    const toolFail = `tool-fail-bg-${turn}`;
    const failId = `fail-bg-${turn}`;
    launchCommand(
      toolFail,
      failId,
      {
        tool: 'Bash',
        input: { command: 'pnpm build', description: '建置前端', run_in_background: true },
        text: `Command running in background with ID: ${failId}.`,
      },
      BUILD_OUTPUT,
    );
    // A monitor watches until the session ends; `TaskStop` cannot stop this one.
    const monitorId = `monitor-bg-${turn}`;
    launchCommand(`tool-monitor-bg-${turn}`, monitorId, {
      tool: 'Monitor',
      input: { description: '監看建置', command: WATCH_COMMAND, timeout_ms: 1_800_000 },
      text: `Monitor started with ID: ${monitorId}.`,
    });
    event({
      kind: 'text',
      turn: id,
      block: '1.0',
      text: '都開始了，完成時我會再告訴你。',
    });
    event({ kind: 'turn_end', turn: id, reason: 'answer', detail: '' });
    event({
      kind: 'tasks_inflight',
      tasks: [
        { id: agentId, type: 'subagent', description: '', command: '', detail: 'Explore' },
        { id: reviewId, type: 'subagent', description: '', command: '', detail: 'general-purpose' },
        { id: testsId, type: 'subagent', description: '', command: '', detail: 'general-purpose' },
        { id: shellId, type: 'shell', description: '', command: TEST_COMMAND, detail: '' },
        { id: failId, type: 'shell', description: '', command: 'pnpm build', detail: '' },
        {
          id: monitorId,
          type: 'monitor',
          description: '監看建置',
          command: WATCH_COMMAND,
          detail: '',
        },
      ],
    });

    tasks.later(testsId, 600, () => session.agentStarts(testsId));
    tasks.later(agentId, 600, () => {
      event({
        kind: 'tool_start',
        id: `${agentId}-grep`,
        tool: 'Grep',
        input: { pattern: 'refresh_token' },
        agent: agentId,
      });
      event({
        kind: 'tool_end',
        id: `${agentId}-grep`,
        isError: false,
        text: 'src/auth.rs:12\nsrc/session.rs:88\nsrc/client.rs:41',
        agent: agentId,
      });
    });
    tasks.later(testsId, 1200, () => {
      // A subagent may change model on the way; its row shows the latest.
      event({ kind: 'agent_step', agent: testsId, model: 'claude-fable-5-1', effort: 'max' });
    });
    tasks.later(agentId, 1200, () => {
      event({
        kind: 'tool_start',
        id: `${agentId}-read`,
        tool: 'Read',
        input: { file_path: `${session.cwd()}/src/auth.rs` },
        agent: agentId,
      });
      event({
        kind: 'tool_end',
        id: `${agentId}-read`,
        isError: false,
        text: 'pub fn refresh() {…}',
        agent: agentId,
      });
    });
    tasks.later(failId, 3000, () => {
      tasks.ended(failId);
      event({
        kind: 'task_end',
        task: failId,
        tool: toolFail,
        status: 'failed',
        summary: 'Background command "建置前端" failed (exit code 1)',
        result: 'error TS2322: Type string is not assignable to type number.\n',
      });
    });
    tasks.later(testsId, 3000, () => {
      tasks.ended(testsId);
      event({ kind: 'agent_end', agent: testsId, reason: 'error', answer: '' });
      session.agentEnds(testsId);
    });
    tasks.later(reviewId, 4000, () => {
      tasks.ended(reviewId);
      event({ kind: 'agent_end', agent: reviewId, reason: 'aborted', answer: '' });
    });
    tasks.later(agentId, 5000, () => {
      tasks.ended(agentId);
      event({
        kind: 'agent_end',
        agent: agentId,
        reason: 'answer',
        answer: '找到 **3 處**用法：`auth.rs`、`session.rs`、`client.rs`。',
      });
    });
    tasks.later(shellId, 9000, () => {
      tasks.ended(shellId);
      event({
        kind: 'task_end',
        task: shellId,
        tool: toolShell,
        status: 'completed',
        summary: 'Background command "跑完整測試" completed (exit code 0)',
        result: 'running 42 tests\ntest result: ok. 42 passed; 0 failed\n',
      });
    });
  };
}
