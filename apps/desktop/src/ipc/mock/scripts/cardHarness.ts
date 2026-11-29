// Test support for the scripted chat bridge: what its question and plan cards say, and how the
// turns that wait on one end.
import { expect } from 'vitest';
import { event, turnEnd } from './chatHarness';

const CARDS = {
  question: {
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
  },
  plan: {
    tool: 'ExitPlanMode',
    input: {
      plan: '## 計畫\n\n1. 修正 `auth.rs` 的 token 更新\n2. 補上測試\n3. 執行 `cargo test`',
    },
  },
};

type Card = keyof typeof CARDS;

function opening(turn: number, prompt: string, asked: readonly unknown[]): unknown[] {
  return [
    event({ kind: 'turn_start', turn: `mock-turn-${turn}` }),
    event({ kind: 'step', model: 'claude-opus-5-5', effort: 'xhigh' }),
    ...asked,
    event({ kind: 'user_ref', ref: expect.any(String), text: prompt }),
  ];
}

const callStart = (card: Card, turn: number) =>
  event({ kind: 'tool_start', id: `tool-${card}-${turn}`, ...CARDS[card], agent: null });

/**
 * What the turn of a prompt that asks a question or proposes a plan says: the view gets a card.
 * A plan's call is heard before its card: its end says whether the plan went ahead.
 */
export function asking(card: Card, turn: number, prompt: string): unknown[] {
  const request = {
    type: 'permission',
    id: String(turn),
    kind: card,
    ...CARDS[card],
    canRemember: false,
    suggestions: [],
  };
  return opening(turn, prompt, card === 'plan' ? [callStart(card, turn), request] : [request]);
}

/** The same turn when the terminal asks instead: all the view sees is the call start. */
export function askingInTerminal(card: Card, turn: number, prompt: string): unknown[] {
  return opening(turn, prompt, [callStart(card, turn)]);
}

const callEnd = (card: Card, turn: number, isError: boolean, text: string) =>
  event({ kind: 'tool_end', id: `tool-${card}-${turn}`, isError, text, agent: null });

const said = (turn: number) => {
  const id = `mock-turn-${turn}`;
  return [event({ kind: 'text', turn: id, block: '0.0', text: '好的，收到。' }), turnEnd(id)];
};

/** How that turn ends once the person has answered; `inTerminal` names the call the view saw. */
export function acknowledged(turn: number, inTerminal?: Card): unknown[] {
  const call = inTerminal ? [callEnd(inTerminal, turn, false, 'Answered in the terminal.')] : [];
  return [...call, ...said(turn)];
}

/** How a plan's turn ends once the person approved it in the view. */
export function planApproved(turn: number): unknown[] {
  const approved = 'User has approved your plan. You can now start coding.';
  return [callEnd('plan', turn, false, approved), ...said(turn)];
}

/** How a plan's turn ends when the person keeps planning. */
export function planKept(turn: number): unknown[] {
  return [callEnd('plan', turn, true, 'The person wants to keep planning.'), ...said(turn)];
}

/**
 * What a stop leaves of a turn; `card` names the request whose card the view still showed, which
 * goes with the turn.
 */
export function stopped(turn: number, card?: string): unknown[] {
  const cancelled =
    card === undefined ? [] : [{ type: 'permission_cancel', id: card, reason: 'aborted' }];
  return [...cancelled, turnEnd(`mock-turn-${turn}`, 'aborted')];
}
