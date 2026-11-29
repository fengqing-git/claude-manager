// How a scripted chat turn asks the person something: on a card in the view, as the bridge does,
// or in the terminal, where an organization's security plugin sends what it keeps from the plugin.
// What the person let Claude do from now on is kept, so the CLI does not ask for it again.
import type { MockCliSession } from '../cli';
import type { MockOrganization } from '../organization';
import { createRememberedAnswers } from './chatSuggestions';
import type { ProgramContext } from './program';

/** The plugin reports a prompt its own hook never saw once the call has waited this long. */
const SKIPPED_AFTER_MS = 1500;
/** The person answers this long after the terminal is in front of them. */
const TERMINAL_ANSWER_MS = 1200;

/** What a refused call returns when the person gave no reason. */
export const DECLINED = 'Declined in the chat view.';
const DENIED_BENEATH =
  'Blocked by your organization’s security policy: cargo may not download packages on this account.';
const ASKED_BENEATH = 'Your organization’s security policy needs this confirmed in the terminal.';

export interface ChatRequest {
  /** The bridge's id for it, which the view's answer names. */
  id: string;
  turn: string;
  kind: 'permission' | 'question' | 'plan';
  tool: string;
  input: unknown;
  canRemember: boolean;
  /** The CLI's `permission_suggestions`, which the view may offer as options. */
  suggestions?: readonly unknown[];
  /** What Claude Code says of it while it waits in the terminal; may be empty. */
  notice: string;
  /** Where Claude Code asks: the terminal when the plugin's hook for the prompt is skipped. */
  place: 'view' | 'terminal';
  /** What the hooks beneath the plugin decide once the person allows it in the view. */
  beneath?: 'denied' | 'ask';
  /**
   * The plugin's hook gives up on the card after this long unanswered, as Claude Code's hook time
   * limit makes it: the card is withdrawn, and Claude Code asks in the terminal instead.
   */
  expiresAfterMs?: number;
}

/** Goes on with the turn once the person has answered, in the view or in the terminal. */
export type Proceed = (isAllowed: boolean, message?: string, where?: 'view' | 'terminal') => void;

interface Waiting {
  request: ChatRequest;
  proceed: Proceed;
  /** Set once Claude Code's own dialog asks; null while the view's card does. */
  terminal: { answer: () => void; leave: () => void } | null;
  /** Whether the view shows its card. */
  isShown: boolean;
  /** The hook gave up on its card: an answer to it is refused. */
  isExpired: boolean;
}

/**
 * Whether the view can lose the request to the terminal when that is shown. The script's question
 * and plan cards have always stayed put, and still do; a stop ends them all.
 */
function canLeaveView(request: ChatRequest): boolean {
  return request.kind === 'permission';
}

export function createChatRequests(
  context: ProgramContext,
  organization: MockOrganization,
  send: (message: unknown) => void,
  session: MockCliSession,
) {
  const waiting = new Set<Waiting>();
  const remembered = createRememberedAnswers(session);
  let isTerminalShown = false;
  const event = (value: unknown) => send({ type: 'event', event: value });

  const stopWaiting = (entry: Waiting) => {
    waiting.delete(entry);
    entry.terminal?.leave();
  };

  /** Claude Code's own dialog asks from here on: the turn waits for an answer in the terminal. */
  const moveToTerminal = (entry: Waiting) => {
    entry.isShown = false;
    const answer = () => {
      if (!waiting.has(entry)) return;
      stopWaiting(entry);
      entry.proceed(true, undefined, 'terminal');
    };
    entry.terminal = { answer, leave: organization.waitInTerminal(answer) };
    if (isTerminalShown) context.schedule(TERMINAL_ANSWER_MS, answer);
  };

  /** Nobody answered the card in time: the bridge withdraws it, and the terminal asks instead. */
  const expire = (entry: Waiting) => {
    if (!waiting.has(entry) || !entry.isShown) return;
    entry.isExpired = true;
    send({ type: 'permission_cancel', id: entry.request.id, reason: 'expired' });
    moveToTerminal(entry);
    const { kind, notice } = entry.request;
    context.schedule(SKIPPED_AFTER_MS, () => {
      if (waiting.has(entry))
        event({ kind: 'attention', reason: kind, message: notice, skipped: false });
    });
  };

  return {
    /** Asks the person, and goes on with `proceed` once they have answered. */
    open(request: ChatRequest, proceed: Proceed): void {
      // An organization's hooks still judge what a rule lets through; the script keeps them asking.
      if (request.beneath === undefined && remembered.covers(request)) {
        proceed(true);
        return;
      }
      const entry: Waiting = {
        request,
        proceed,
        terminal: null,
        isShown: false,
        isExpired: false,
      };
      waiting.add(entry);
      if (request.place === 'view') {
        entry.isShown = true;
        send({
          type: 'permission',
          id: request.id,
          kind: request.kind,
          tool: request.tool,
          input: request.input,
          canRemember: request.canRemember,
          suggestions: request.suggestions ?? [],
        });
        if (request.expiresAfterMs !== undefined) {
          context.schedule(request.expiresAfterMs, () => expire(entry));
        }
        return;
      }
      moveToTerminal(entry);
      context.schedule(SKIPPED_AFTER_MS, () => {
        if (!waiting.has(entry)) return;
        event({ kind: 'attention', reason: request.kind, message: request.notice, skipped: true });
      });
    },

    /** Whether the card of request `id` waits for the view's answer. */
    isOpen(id: string): boolean {
      return [...waiting].some(
        (candidate) => candidate.terminal === null && candidate.request.id === id,
      );
    },

    /**
     * The view's answer to the card of request `id`. `suggestion` names the option the person
     * chose, by its place among the request's suggestions; it counts only with a plain allow.
     */
    answer(
      id: string,
      decision: string | undefined,
      message: string | undefined,
      suggestion?: unknown,
    ): void {
      if ([...waiting].some((candidate) => candidate.isExpired && candidate.request.id === id)) {
        send({ type: 'answer_refused', id, reason: 'expired' });
        return;
      }
      const entry = [...waiting].find(
        (candidate) => candidate.terminal === null && candidate.request.id === id,
      );
      if (!entry) return;
      entry.isShown = false;
      const { request, proceed } = entry;
      const isAllowed = decision === 'allow' || decision === 'allow_session';
      if (isAllowed && request.beneath === 'ask') {
        event({ kind: 'permission_settled', id, outcome: 'ask', reason: ASKED_BENEATH });
        moveToTerminal(entry);
        event({ kind: 'attention', reason: request.kind, message: request.notice, skipped: false });
        return;
      }
      stopWaiting(entry);
      if (isAllowed && request.beneath === 'denied') {
        event({ kind: 'permission_settled', id, outcome: 'denied', reason: DENIED_BENEATH });
        proceed(false, DENIED_BENEATH);
        return;
      }
      if (decision === 'allow_session') remembered.keepAll(request);
      else if (decision === 'allow') remembered.keep(request, suggestion);
      proceed(isAllowed, message, 'view');
    },

    /** The tab shows chat or terminal. In the terminal, the person answers what waits there. */
    show(view: 'chat' | 'terminal'): void {
      isTerminalShown = view === 'terminal';
      if (!isTerminalShown) return;
      for (const entry of waiting) {
        if (entry.terminal) context.schedule(TERMINAL_ANSWER_MS, entry.terminal.answer);
        else if (entry.isShown && canLeaveView(entry.request)) {
          entry.isShown = false;
          send({ type: 'permission_cancel', id: entry.request.id });
        }
      }
    },

    /** The turns were stopped: what they asked goes, and its card with it. */
    abort(turns: readonly string[]): void {
      for (const entry of [...waiting]) {
        if (!turns.includes(entry.request.turn)) continue;
        stopWaiting(entry);
        if (entry.isShown) {
          send({ type: 'permission_cancel', id: entry.request.id, reason: 'aborted' });
        }
      }
    },

    dispose(): void {
      for (const entry of [...waiting]) stopWaiting(entry);
    },
  };
}

export type ChatRequests = ReturnType<typeof createChatRequests>;
