// A scripted leader turn for the mock chat: it checks its helpers, hands one a task, and waits
// for the report through the mock daemon's team, so the task card has a real job to follow. The
// app adopts the task to this conversation (`team.adopt`); the helper's question part-way
// (loginRun) then waits for the conversation as a notification.
import type { ProgramContext } from './program';

const WAIT_POLL_MS = 1000;
const WAIT_LIMIT_MS = 50_000;
const MAX_WAITS = 8;

const TASK = {
  account: 'Personal',
  title: '補上登入表單的錯誤提示',
  task: '在 src/login/LoginForm.tsx 補上欄位錯誤提示，email 格式與密碼長度不符時顯示在欄位下方；補測試並 commit。',
  model: 'sonnet',
  effort: 'high',
};

export function runTeamTurn(
  context: ProgramContext,
  event: (value: unknown) => void,
  turn: string,
): void {
  const { team } = context;
  event({ kind: 'turn_start', turn });
  event({ kind: 'step', model: 'claude-opus-5-5', effort: 'xhigh' });
  event({
    kind: 'text',
    turn,
    block: '0.0',
    text: '前端的錯誤提示交給 Personal 處理，我先看看誰有空。',
  });
  event({
    kind: 'tool_start',
    id: `team-helpers-${turn}`,
    tool: 'mcp__team__helpers',
    input: {},
    agent: null,
  });
  context.schedule(400, () => {
    event({
      kind: 'tool_end',
      id: `team-helpers-${turn}`,
      isError: false,
      text: team?.helpers() ?? '{"helpers": []}',
      agent: null,
    });
    event({
      kind: 'tool_start',
      id: `team-delegate-${turn}`,
      tool: 'mcp__team__delegate',
      input: TASK,
      agent: null,
    });
  });
  context.schedule(900, () => {
    const reply = team?.delegate(TASK) ?? { isError: true, text: 'team tools are not available' };
    event({ kind: 'tool_end', id: `team-delegate-${turn}`, agent: null, ...reply });
    const job = reply.isError ? null : (JSON.parse(reply.text) as { job: string }).job;
    if (!job) {
      event({ kind: 'text', turn, block: '1.0', text: '沒辦法派工，我自己來。' });
      event({ kind: 'turn_end', turn, reason: 'answer', detail: '' });
      return;
    }
    // As a leader does: one wait at a time, each up to the tool's limit, until the task stops.
    let round = 0;
    const waitOnce = () => {
      round += 1;
      const id = `team-wait-${turn}-${round}`;
      event({
        kind: 'tool_start',
        id,
        tool: 'mcp__team__wait',
        input: { jobs: [job], wait_ms: WAIT_LIMIT_MS },
        agent: null,
      });
      let waited = 0;
      const poll = () => {
        const snapshot = team?.job(job);
        waited += WAIT_POLL_MS;
        const settled =
          !snapshot || ['done', 'failed', 'cancelled', 'paused'].includes(snapshot.state);
        if (!settled && waited < WAIT_LIMIT_MS) {
          context.schedule(WAIT_POLL_MS, poll);
          return;
        }
        // The leader now knows how it stands: only its helper's messages still wait for it.
        if (settled && snapshot) team?.learned(job);
        event({
          kind: 'tool_end',
          id,
          isError: false,
          text: JSON.stringify({ jobs: snapshot ? [snapshot] : [] }),
          agent: null,
        });
        if (!settled && round < MAX_WAITS) {
          context.schedule(300, waitOnce);
          return;
        }
        const answer =
          snapshot?.state === 'done'
            ? `Personal 做完了，改在分支 \`${snapshot.branch}\`。我看過 diff，可以合併。`
            : settled
              ? 'Personal 那邊停下來了，等你決定要不要繼續。'
              : 'Personal 還在做，進度都在任務卡上；做完我再告訴你。';
        event({ kind: 'text', turn, block: '2.0', text: answer });
        event({ kind: 'turn_end', turn, reason: 'answer', detail: '' });
      };
      context.schedule(WAIT_POLL_MS, poll);
    };
    waitOnce();
  });
}
