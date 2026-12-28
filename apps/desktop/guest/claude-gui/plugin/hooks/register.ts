// Mirrors one interactive session to the bridge beside it (../../bridge.py), which relays to the
// Claude Manager chat view. Only a chat tab's session has a bridge: in any other, and once the
// bridge cannot be reached, every hook passes its event on untouched, so the terminal keeps working
// and a permission question the view cannot answer stays the terminal's. On a monitored seat the
// plugin also keeps the seat's monitoring record (monitor.ts), with a bridge or without, and shows
// the seat's renewal reminder in interactive sessions (renewal.tsx).
import type { EngineInterface, Register, SessionAppendInput } from 'claude-code';
import { watchAnnouncements } from './announcements.ts';
import { registerApprovals } from './approvals.ts';
import { noteAsk, noteMode, noteNotification, watchCall } from './attention.ts';
import { bounded, closeLink, cutText, hasLink, MAX_RESULT_CHARS, pump, push } from './channel.ts';
import {
  noteTurnStart,
  readTurnEnd,
  receive,
  reportTurnEnd,
  reportUsage,
  setRunningTurn,
} from './commands.ts';
import { detailOf } from './details.ts';
import { notePrintedEffort } from './effort.ts';
import { isWaitTool, offerWaitTool, serveWait } from './expiry.ts';
import {
  isOwnTurn,
  isStopRow,
  noteFolded,
  notePrompt,
  noteStop,
  noteTurnEnd,
  noteTurnStarts,
} from './held.ts';
import { connect, watchSeat } from './hello.ts';
import { readMcp, registerMcp, settleThenRead } from './mcp.ts';
import { decideModelSwitch, reportModel } from './model.ts';
import { noteOutputStyle, reportModesChanged, reportTypedFast } from './modes.ts';
import {
  followCall,
  mayRecord,
  noteVerdict,
  recordModelSwitch,
  recordNotification,
  recordPromptSubmit,
  recordRefusal,
  recordStartUsage,
  recordTurnEnd,
  registerMonitor,
  startMonitor,
} from './monitor.ts';
import { isOwnDoing, notePrinted } from './printed.ts';
import { registerRenewal, watchRenewal } from './renewal.tsx';
import {
  answerSessionCall,
  isDefaultAsk,
  isSessionTool,
  isShownCall,
  offerSessionTools,
  type Reply,
  SESSION_TOOLS,
} from './sessions.ts';
import { registerSuggest } from './suggest.ts';
import {
  announceAgent,
  followTaskTools,
  handbackOf,
  isOwnStop,
  isPlanToolOffered,
  launchedBy,
  offerPlanTool,
  PLAN_GUIDE,
  reportAgentStep,
  reportNotification,
  showPlan,
} from './tasks.ts';
import { limitOf, readToolLimit } from './tools.ts';
import { noteAgentCwd, reportCwd, worktreeOf } from './worktree.ts';

const PLAN_TOOL = 'mcp__cm__update_plan';
const MAX_EFFORT_ARGS_CHARS = 100;
const MAX_IN_FLIGHT_TASKS = 200;
const MAX_REF_TEXT_CHARS = 200;
/**
 * As much of a prompt's row as tells it from any other (`MAX_READ_UNITS`,
 * crates/cm-chat/src/conversation/reach/mod.rs).
 */
const MAX_READ_TEXT_CHARS = 20_000;
/**
 * The commands the view runs for its model menu and its MCP list, whose answer it hears from the
 * plugin itself.
 */
const MODE_COMMANDS: ReadonlySet<string> = new Set(['fast', 'output-style', 'model', 'mcp']);

/** Where a prompt came from; one the app submits as the person's is told from a plugin's own. */
function originOf(origin: { kind: string }): string {
  const isAsUser = origin.kind === 'plugin' && 'asUser' in origin && origin.asUser === true;
  return isAsUser ? 'plugin_user' : origin.kind;
}

/** Origins of what the person wrote (`is_persons`, crates/cm-chat/src/conversation/events.rs). */
const PERSON_ORIGINS: ReadonlySet<string> = new Set(['composer', 'bridge', 'plugin_user']);

/** A prompt the person wrote: typed here or in the terminal, never a delivery or a tool's result. */
function isPersonRow(e: SessionAppendInput): boolean {
  const { message, origin } = e;
  return (
    PERSON_ORIGINS.has(originOf(origin)) &&
    message.type === 'user' &&
    message.isMeta !== true &&
    !message.content.some((block) => block.type === 'tool_result')
  );
}

/**
 * A prompt folded into the running turn: typed while Claude worked, and read by it from its next
 * request on. The row a prompt of a turn's own makes is the person's (`isPersonRow`).
 */
function isFoldedPrompt(e: SessionAppendInput): boolean {
  return (
    e.message.type === 'attachment' &&
    e.message.name === 'queued_command' &&
    e.origin.kind !== 'task-notification'
  );
}

/** Shows a call the plugin answers itself as one of the conversation's, with its answer. */
async function shown(
  { id, tool, input, agent }: { id: string; tool: unknown; input: unknown; agent: unknown },
  answered: () => Promise<Reply>,
): Promise<Reply> {
  push({ kind: 'tool_start', id, tool, input: bounded(input), agent });
  const reply = await answered();
  const isError = 'deny' in reply;
  const text = cutText(isError ? reply.deny : reply.result, MAX_RESULT_CHARS);
  push({ kind: 'tool_end', id, isError, text, agent, task: null });
  return reply;
}

async function lastAssistantText($: EngineInterface): Promise<string> {
  const messages = await $.session.messages();
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const message = messages[index];
    if (message?.role === 'assistant' && message.text) return cutText(message.text, 600);
  }
  return '';
}

export const register: Register = (on) => {
  watchSeat(on);
  registerMonitor(on);
  registerRenewal(on);

  on('session.start', async ($, e, next) => {
    await readToolLimit($);
    const started = await next(e);
    startMonitor($);
    void recordStartUsage($);
    if (e.isInteractive) {
      try {
        if (await connect($, e.surface)) {
          await reportCwd($);
          watchAnnouncements($);
          // An organization may keep a plugin it does not seat from adding tools: the session
          // is mirrored all the same, without the task list tool.
          await offerPlanTool($).catch((error: unknown) => {
            $.ui.log(`cm: no task list tool: ${cutText(String(error), 200)}`, { to: 'debug' });
          });
          await offerSessionTools($).catch((error: unknown) => {
            $.ui.log(`cm: no sub-session tools: ${cutText(String(error), 200)}`, { to: 'debug' });
          });
          // Without it a question's or a plan's card goes back to the terminal in time, as before.
          await offerWaitTool($).catch((error: unknown) => {
            $.ui.log(`cm: no wait tool: ${cutText(String(error), 200)}`, { to: 'debug' });
          });
          void pump($);
          void receive($);
          settleThenRead($);
        }
      } catch (error) {
        closeLink();
        $.ui.log(`cm: no chat view: ${cutText(String(error), 200)}`, { to: 'debug' });
      }
      // After the link: a session linked to the chat view gets no toast.
      watchRenewal($);
    }
    return started;
  });

  on('prompt.submit', async ($, e, next) => {
    if (!hasLink()) return next(e);
    if (e.origin.kind === 'task-notification') {
      void reportNotification($, e.text);
    } else if (!e.isMeta) {
      push({
        kind: 'user',
        text: e.text,
        origin: originOf(e.origin),
        images: e.attachments?.filter((item) => item.type === 'image').length ?? 0,
      });
    }
    return next(e);
  });

  // A subagent's notification raises no `prompt.submit`, but its conversation keeps the row. A
  // person's prompt is kept here too, under the id the view needs to go back to it.
  on('session.append', async ($, e, next) => {
    if (!hasLink()) return next(e);
    const texts = e.message.content.flatMap((block) =>
      block.type === 'text' && typeof block.text === 'string' ? [block.text] : [],
    );
    if (e.agentId === undefined) {
      if (isStopRow(e, texts[0] ?? '')) noteStop();
      notePrinted(texts, isOwnDoing($, e.origin));
      notePrintedEffort(texts);
    }
    if (e.origin.kind === 'task-notification') {
      void reportNotification($, texts.join('\n'));
    } else if (e.agentId === undefined && isPersonRow(e)) {
      push({ kind: 'user_ref', ref: e.uuid, text: cutText(texts[0] ?? '', MAX_REF_TEXT_CHARS) });
    }
    if (e.agentId === undefined && (isFoldedPrompt(e) || isPersonRow(e))) {
      const text = texts.join('\n');
      if (isFoldedPrompt(e)) noteFolded(text);
      else notePrompt(text);
      push({ kind: 'user_read', text: cutText(text, MAX_READ_TEXT_CHARS) });
    }
    return next(e);
  });

  on('classic.Stop', async (_$, e, next) => {
    if (hasLink() && Array.isArray(e.background_tasks)) {
      push({
        kind: 'tasks_inflight',
        tasks: e.background_tasks.slice(0, MAX_IN_FLIGHT_TASKS).map((task) => ({
          id: task.id,
          type: task.type,
          description: task.description,
          command: task.command ?? '',
          detail: task.agent_type ?? task.name ?? task.tool ?? '',
        })),
      });
    }
    return next(e);
  });

  on('command.run', async ($, e, next) => {
    if (!hasLink()) return next(e);
    const result = await next(e);
    const isOwn = isOwnDoing($, e.origin);
    if (!isOwn || !MODE_COMMANDS.has(e.command)) {
      push({
        kind: 'command_output',
        name: e.command,
        // The view only needs to tell a typed `/effort ultracode` from other commands' arguments.
        args:
          e.command === 'effort' && typeof e.args === 'string'
            ? cutText(e.args, MAX_EFFORT_ARGS_CHARS)
            : '',
        text: cutText(result.text ?? '', MAX_RESULT_CHARS),
      });
    }
    // The model menu follows the modes switched elsewhere, in the terminal as a rule.
    if (!isOwn && e.command === 'fast') {
      void reportTypedFast($, typeof e.args === 'string' ? e.args : '', result.text ?? '');
    } else if (!isOwn && (e.command === 'output-style' || e.command === 'config')) {
      void reportModesChanged($);
    }
    return result;
  });

  on('turn.start', async ($, e, next) => {
    if (e.agentId === undefined) {
      noteTurnStarts(e.turnId);
      const isLinked = hasLink();
      if (isLinked) {
        setRunningTurn(e.turnId);
        push({ kind: 'turn_start', turn: e.turnId, session: await $.session.id() });
        await reportCwd($);
      }
      if (isLinked || mayRecord()) await noteTurnStart($);
      if (isLinked && isOwnTurn(e.turnId)) {
        const started = await next(e);
        // Ended before its first request; one that ended by itself needs no end.
        await $.turn.abort({ turnId: e.turnId }).catch(() => {});
        return started;
      }
    }
    return next(e);
  });

  // A plugin above may send this event past this one: each main turn's start and the end of a
  // worktree tool's call read the directory as well.
  on('classic.CwdChanged', ($, e, next) => {
    if (hasLink() && e.agent_id === undefined) void reportCwd($, e.new_cwd);
    return next(e);
  });

  on('turn.step', async function* ($, e, next) {
    const isMain = e.agentId === undefined;
    if (!hasLink()) return yield* next(e);
    if (isMain) push({ kind: 'step', model: e.model, effort: e.effort ?? null });
    else if (e.agentId) reportAgentStep(e.agentId, e.model, e.effort ?? null);
    const stream = next(e);
    while (true) {
      const piece = await stream.next();
      if (piece.done) {
        if (isMain) await reportUsage($);
        return piece.value;
      }
      const chunk = piece.value;
      if (isMain && chunk.kind === 'text') {
        push({
          kind: 'text',
          turn: e.turnId,
          block: `${e.index}.${chunk.index}`,
          text: chunk.text,
        });
      } else if (isMain && chunk.kind === 'thinking') {
        push({
          kind: 'thinking',
          turn: e.turnId,
          block: `${e.index}.${chunk.index}`,
          text: chunk.text,
        });
      }
      if (isMain && chunk.kind === 'stop' && chunk.usage) {
        push({ kind: 'tokens', output: chunk.usage.output_tokens });
      }
      yield chunk;
    }
  });

  // The summary takes a while, and nothing is read meanwhile. One that fails says no end: the
  // turn's next step does.
  on('classic.PreCompact', (_$, e, next) => {
    if (hasLink() && e.agent_id === undefined) push({ kind: 'compact', isOn: true });
    return next(e);
  });

  on('classic.PostCompact', (_$, e, next) => {
    if (hasLink() && e.agent_id === undefined) push({ kind: 'compact', isOn: false });
    return next(e);
  });

  on('classic.PreModelSwitch', async (_$, e, next) => decideModelSwitch(e, await next(e)));

  // Whoever switched: the view's `/model`, one typed in the terminal, fast mode, a fallback.
  on('classic.PostModelSwitch', ($, e, next) => {
    recordModelSwitch($, e);
    if (hasLink()) reportModel(e.to_model, e.source);
    return next(e);
  });

  on('agent.spawn', async (_$, e, next) => {
    // A spawn from the main loop carries the mode the session is in now, which decides who
    // settles an ask: a turn's prompt may be long past.
    if (hasLink() && e.parentAgentId === undefined) noteMode(e.permissionMode);
    const result = await next(e);
    if (hasLink() && 'agentId' in result && result.agentId) {
      push({
        kind: 'agent_start',
        tool: e.tool_use_id,
        agent: result.agentId,
        description: e.description,
        type: e.subagentType,
        isBackground: e.background,
        // The agent whose loop spawned it, so the view can nest it; null from the main loop.
        parent: e.parentAgentId ?? null,
      });
      announceAgent(result.agentId);
    }
    return result;
  });

  on('tool.check', async ($, e, next) => {
    const limit = limitOf(e.tool);
    if (limit) return limit;
    const verdict = await next(e);
    if (hasLink() && verdict.decision === 'ask') {
      noteAsk($, e.tool_use_id, verdict.plugin ?? verdict.hook);
    }
    noteVerdict($, e.tool_use_id, verdict.decision);
    return verdict;
  });

  on('tool.check', { tool: PLAN_TOOL }, (_$, e, next) => {
    const limit = limitOf(e.tool);
    if (limit) return limit;
    return isPlanToolOffered() ? { decision: 'allow' } : next(e);
  });

  // The view asks the person itself: a start waits on its card unless their own message asked
  // for it. That stands in for Claude Code's default ask alone; a deny, and an ask that a rule, a
  // hook, a plugin beneath or the organization made, stand.
  for (const tool of SESSION_TOOLS) {
    on('tool.check', { tool }, async (_$, e, next) => {
      const limit = limitOf(e.tool);
      if (limit) return limit;
      const verdict = await next(e);
      return isSessionTool(tool) && isDefaultAsk(verdict, e.ceiling)
        ? { decision: 'allow' }
        : verdict;
    });
  }

  // The plan tool is registered only once the bridge answers, so a request without it gets no guide.
  on('prompt.compose', async (_$, e, next) => {
    const composed = await next(e);
    if (hasLink()) noteOutputStyle(e.outputStyle?.name ?? null);
    if (!isPlanToolOffered() || !e.tools.includes(PLAN_TOOL)) return composed;
    return {
      sections: [...composed.sections, { id: 'cm:plan', text: PLAN_GUIDE, scope: 'session' }],
    };
  });

  on('tool.call', async ($, e, next) => {
    const {
      tool,
      tool_use_id: use,
      agentId: agent,
      consent: _consent,
      ...input
    } = e as Record<string, unknown>;
    // The hooks' own poll of the bridge, never a call of the session's: nothing is told or kept.
    if (isWaitTool(tool)) return serveWait($, input, next.origin);
    if (tool === PLAN_TOOL && isPlanToolOffered()) {
      showPlan(Array.isArray(input.items) ? input.items : []);
      return { result: 'The task list is updated.' };
    }
    const newId = async () => e.tool_use_id ?? `${e.tool}-${await $.clock.now()}`;
    if (isSessionTool(tool) && hasLink()) {
      const answered = () => answerSessionCall($, tool, input, agent, next.signal);
      if (!isShownCall(tool)) return answered();
      return shown({ id: await newId(), tool, input, agent }, answered);
    }
    const beneath = () => followCall($, e, () => next(e));
    if (!hasLink()) return beneath();
    if (isOwnStop(tool, input, next.origin.plugin, $.plugin.name)) return beneath();
    if (typeof agent === 'string') await noteAgentCwd($, agent);
    if (tool === 'TodoWrite' && Array.isArray(input.todos)) {
      showPlan(input.todos);
      return beneath();
    }
    const id = await newId();
    push({ kind: 'tool_start', id, tool, input: bounded(input), agent });
    const unwatch = watchCall($, { id: use, tool, input }, next.signal);
    const result = await beneath().finally(unwatch);
    followTaskTools(tool, input, result.result);
    const task = result.isError === true ? null : launchedBy(tool, result.result, result.text);
    const detail =
      agent === undefined && result.isError !== true && result.deny === undefined
        ? detailOf(tool, result.result)
        : undefined;
    push({
      kind: 'tool_end',
      id,
      isError: result.isError === true || result.deny !== undefined,
      text: cutText(
        handbackOf(tool, result.result) ?? result.text ?? result.deny ?? '',
        MAX_RESULT_CHARS,
      ),
      agent,
      task,
      worktree: worktreeOf(tool, result.result),
      ...(detail === undefined ? {} : { detail }),
    });
    if (agent === undefined && (tool === 'EnterWorktree' || tool === 'ExitWorktree')) {
      await reportCwd($);
    }
    return result;
  });

  registerApprovals(on);
  registerMcp(on);
  registerSuggest(on);

  on('classic.Notification', ($, e, next) => {
    recordNotification($, e);
    if (hasLink()) {
      noteMode(e.permission_mode);
      noteNotification(e.notification_type, e.message);
    }
    return next(e);
  });

  on('classic.UserPromptSubmit', ($, e, next) => {
    recordPromptSubmit($, e);
    if (hasLink()) noteMode(e.permission_mode);
    return next(e);
  });

  on('turn.complete', async ($, e, next) => {
    recordRefusal($, e);
    const isLinked = hasLink();
    if (e.agentId !== undefined) {
      if (isLinked) {
        push({
          kind: 'agent_end',
          agent: e.agentId,
          reason: e.reason,
          answer: cutText(e.answer, MAX_RESULT_CHARS),
        });
      }
    } else if (isLinked || mayRecord()) {
      let isCut = false;
      if (isLinked) {
        setRunningTurn(null);
        isCut = noteTurnEnd(e.turnId, e.reason);
      }
      const detail = isLinked && e.reason === 'error' ? await lastAssistantText($) : '';
      const reading = await readTurnEnd($);
      if (isLinked) {
        reportTurnEnd(e, detail, reading, isCut);
        // A server may have dropped or come back during the turn.
        void readMcp($);
      }
      recordTurnEnd($, e.reason, reading);
    }
    return next(e);
  });
};
