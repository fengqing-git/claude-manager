// The cards a scripted chat turn puts up, what Claude Code says of each when the terminal asks
// instead, and the turn that waits on one.
import type { MockCliSession } from '../cli';
import type { TurnSession } from './chatTurns';

export const QUESTION = {
  kind: 'question',
  tool: 'AskUserQuestion',
  input: {
    questions: [
      {
        question: '要先修哪個部分？',
        header: '範圍',
        options: [
          { label: '登入', description: '先修 token 更新' },
          { label: '付款', description: '先修回呼驗證' },
        ],
      },
    ],
  },
  notice: '要先修哪個部分？',
} as const;

export const PLAN = {
  kind: 'plan',
  tool: 'ExitPlanMode',
  input: {
    plan: '## 計畫\n\n1. 修正 `auth.rs` 的 token 更新\n2. 補上測試\n3. 執行 `cargo test`',
  },
  notice: '',
} as const;

/** What the call returns once the person approved the plan in the view. */
export const PLAN_APPROVED = 'User has approved your plan. You can now start coding.';
/** The plugin's words when the person keeps planning. */
export const PLAN_KEPT = 'The person wants to keep planning.';
export const ANSWERED_IN_TERMINAL = 'Answered in the terminal.';

/** What the scripted bridge lends the card turns. */
export interface CardSession extends TurnSession {
  cli: MockCliSession;
}

export function createCardTurns(session: CardSession) {
  const { event } = session;
  return {
    /**
     * Puts up a card; `beneath` is what the organization says once the person has answered it,
     * `expiresAfterMs` how long the plugin's hook waits for an answer before the terminal asks.
     */
    ask(card: typeof QUESTION | typeof PLAN, beneath?: 'ask', expiresAfterMs?: number): void {
      const turn = session.begin();
      const serial = session.serial();
      const place = session.place();
      const isPlan = card.kind === 'plan';
      // The view answers these calls on a card and shows no row for them; a plan's end tells it
      // the plan went ahead. With no card to come, the call is all it hears before the plugin
      // notices the prompt went past it.
      const call = place === 'terminal' || isPlan ? `tool-${card.kind}-${serial}` : null;
      if (call) {
        event({ kind: 'tool_start', id: call, tool: card.tool, input: card.input, agent: null });
      }
      const request = {
        ...card,
        id: String(serial),
        turn,
        canRemember: false,
        suggestions: [],
        place,
        beneath,
        expiresAfterMs,
      };
      session.requests.open(request, (isAllowed, _message, where) => {
        // The footer shows the new mode by the time the view hears the plan went ahead.
        if (isPlan && isAllowed) session.cli.leavePlan();
        if (call) {
          const inTerminal = where === 'terminal';
          event({
            kind: 'tool_end',
            id: call,
            isError: !inTerminal && !isAllowed,
            text: inTerminal ? ANSWERED_IN_TERMINAL : isAllowed ? PLAN_APPROVED : PLAN_KEPT,
            agent: null,
          });
        }
        event({ kind: 'text', turn, block: '0.0', text: '好的，收到。' });
        event({ kind: 'turn_end', turn, reason: 'answer', detail: '' });
      });
    },
  };
}
