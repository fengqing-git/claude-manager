// Questions, plans and permission requests the person answers in the chat view. What they allow
// there still goes to the hooks beneath with the answer, and a deny or an ask from those stands, so
// the view never answers past a security layer. What they refuse there is final. On a Claude Code
// that limits how long the hook may wait, a card nobody answers in that time moves to Claude
// Code's own dialog in the terminal (expiry.ts).
import type { EngineInterface, On, PreToolUseResult } from 'claude-code';
import { markAsked, markSeen, promptOf, whileInView } from './attention.ts';
import { bounded, call, cutText, hasLink, push } from './channel.ts';
import {
  type Answer,
  type Budget,
  beginWait,
  catchSkipped,
  endWait,
  handOver,
  type PromptKind,
  poll,
  pollFor,
  takeBack,
  type Wait,
} from './expiry.ts';
import { noteClassicCall, recordPermission } from './monitor.ts';

const MAX_REASON_CHARS = 300;
/** How many of the CLI's suggestions the view is shown, and may name by index. */
const MAX_SUGGESTIONS = 8;
/** Why an answer that reached the bridge as the hook ran out of time did not stand. */
const LATE_REASON =
  'Claude Code asked in the terminal: the answer came as its hook ran out of time.';

/** The suggestion the person chose, as the CLI itself wrote it; null when the index names none. */
function chosenOf<Suggestion>(suggestions: readonly Suggestion[], index: unknown) {
  if (typeof index !== 'number' || !Number.isInteger(index)) return null;
  if (index < 0 || index >= MAX_SUGGESTIONS) return null;
  const chosen = suggestions[index];
  return chosen === undefined || chosen === null ? null : [chosen];
}

interface Waiting {
  signal: AbortSignal;
}

/** `next.budget`, where Claude Code gives one. */
function budgetOf(next: Waiting): Budget | undefined {
  return (next as { budget?: Budget }).budget;
}

/**
 * Waits for the person's answer: one poll may last 30 seconds at most, they far longer, but never
 * longer than the hook may. `skipped`: Claude Code went on without the hook; `expired`: the card
 * was taken back before that happened.
 */
async function waitForAnswer(
  $: EngineInterface,
  opened: { id: string; decision?: string },
  next: Waiting,
  wait: Wait,
): Promise<Answer> {
  if (opened.decision && opened.decision !== 'pending') return { decision: opened.decision };
  wait.id = opened.id;
  while (true) {
    if (wait.isAbandoned) return { decision: 'skipped' };
    if (next.signal.aborted) {
      await call($, 'POST', `/permission/${opened.id}/cancel`, {});
      return { decision: 'terminal' };
    }
    const holdMs = pollFor(budgetOf(next), wait.startedAt, await $.clock.now(), wait.limitMs);
    if (holdMs === 0) return (await takeBack($, opened.id)) ?? { decision: 'expired' };
    const answer = await poll($, wait, opened.id, holdMs, next.signal);
    if (wait.isAbandoned) return { decision: 'skipped' };
    if (answer.decision !== 'pending') return answer;
  }
}

/** Puts a request to the view: the id the bridge gave it, and what the person said. */
async function askView(
  $: EngineInterface,
  kind: PromptKind,
  event: object,
  request: Record<string, unknown>,
  next: Waiting,
) {
  const wait = beginWait(kind, event, await $.clock.now());
  try {
    const opened: { id: string; decision?: string } = await call($, 'POST', '/permission', request);
    return { id: opened.id, answer: await whileInView(waitForAnswer($, opened, next, wait)) };
  } catch (error) {
    const { id } = wait;
    if (id === null || wait.isAbandoned) throw error;
    // An answer the bridge has stands: only the polls that should have brought it failed.
    const answer = await handOver($, id).catch(() => null);
    if (answer === null || wait.isAbandoned || next.signal.aborted) throw error;
    return { id, answer };
  } finally {
    endWait(wait);
  }
}

/** Tells the view that what the person allowed there was decided otherwise beneath. */
function reportOverruled(id: string, outcome: 'denied' | 'ask', reason: string | undefined) {
  push({
    kind: 'permission_settled',
    id,
    outcome,
    reason: cutText(reason ?? '', MAX_REASON_CHARS),
  });
}

/**
 * A call the person approved in the view, as the hooks beneath judged it once they saw it with the
 * answer: a deny or an ask from them stands.
 */
function settleApproved(
  id: string,
  beneath: PreToolUseResult,
  input: Record<string, unknown>,
): PreToolUseResult {
  if (beneath.deny !== undefined) {
    reportOverruled(id, 'denied', beneath.deny);
    return beneath;
  }
  if (beneath.ask !== undefined) {
    reportOverruled(id, 'ask', beneath.ask);
    return beneath;
  }
  return { ...beneath, allow: true, updatedInput: beneath.updatedInput ?? input };
}

/** An answer the bridge took as the hook ran out of time: Claude Code asks in the terminal. */
function reportLate(id: string) {
  reportOverruled(id, 'ask', LATE_REASON);
}

export function registerApprovals(on: On) {
  // Every call raises this event, so one that never comes was sent past by a plugin above.
  on('classic.PreToolUse', (_$, e, next) => {
    noteClassicCall(e.tool_use_id);
    if (hasLink()) markSeen(e.tool_use_id);
    return next(e);
  });

  on('classic.PreToolUse', { tool: 'AskUserQuestion' }, async ($, e, next) => {
    if (!hasLink()) return next(e);
    const { tool, tool_use_id: _id, ...input } = e as Record<string, unknown>;
    const request = { kind: 'question', tool, input: bounded(input) };
    const asked = await askView($, 'question', e, request, next);
    if (asked.answer.decision === 'skipped') return {};
    if (asked.answer.decision === 'allow') {
      const answers = asked.answer.answers ?? {};
      return settleApproved(asked.id, await next({ ...e, answers }), { ...input, answers });
    }
    if (asked.answer.decision === 'deny') return { deny: 'The person dismissed the question.' };
    return next(e);
  }).catch(($, e, next) => catchSkipped('question', reportLate, $, e, next));

  on('classic.PreToolUse', { tool: 'ExitPlanMode' }, async ($, e, next) => {
    if (!hasLink()) return next(e);
    const { tool, tool_use_id: _id, ...input } = e as Record<string, unknown>;
    const request = { kind: 'plan', tool, input: bounded(input) };
    const asked = await askView($, 'plan', e, request, next);
    if (asked.answer.decision === 'skipped') return {};
    if (asked.answer.decision === 'allow') return settleApproved(asked.id, await next(e), input);
    if (asked.answer.decision === 'deny') {
      return { deny: asked.answer.message || 'The person wants to keep planning.' };
    }
    return next(e);
  }).catch(($, e, next) => catchSkipped('plan', reportLate, $, e, next));

  on('classic.PermissionRequest', async ($, e, next) => {
    recordPermission($, e);
    if (!hasLink()) return next(e);
    markAsked();
    // A question's or a plan's own dialog is no permission a hook can settle here.
    if (promptOf(e.tool_name)) return next(e);
    const suggestions = Array.isArray(e.permission_suggestions) ? e.permission_suggestions : [];
    const asked = await askView(
      $,
      'permission',
      e,
      {
        kind: 'permission',
        tool: e.tool_name,
        input: bounded(e.tool_input),
        canRemember: (e.permission_suggestions?.length ?? 0) > 0,
        suggestions: bounded(suggestions.slice(0, MAX_SUGGESTIONS)),
      },
      next,
    );
    const { decision } = asked.answer;
    if (decision === 'skipped') return {};
    if (decision === 'allow' || decision === 'allow_session') {
      const beneath = await next(e);
      const judged = beneath.decision;
      if (beneath.block !== undefined) {
        reportOverruled(asked.id, 'denied', beneath.block);
        return beneath;
      }
      if (judged?.behavior === 'deny') {
        reportOverruled(asked.id, 'denied', judged.message);
        return beneath;
      }
      const allowed = judged ?? { behavior: 'allow' as const };
      const remembered =
        decision === 'allow_session'
          ? (e.permission_suggestions ?? [])
          : chosenOf(suggestions, asked.answer.suggestion);
      return {
        ...beneath,
        decision: remembered ? { ...allowed, updatedPermissions: remembered } : allowed,
      };
    }
    if (decision === 'deny') {
      return {
        decision: {
          behavior: 'deny',
          message: asked.answer.message || 'Declined in the Claude Manager chat view.',
        },
      };
    }
    return next(e);
  }).catch(($, e, next) => catchSkipped('permission', reportLate, $, e, next));
}
