// Sub-sessions: new, full conversations of this account that Claude starts from this one, which
// Claude Manager lists under it. The app opens them, puts the start to the person first unless
// they asked for one, tells this conversation each time one finishes a turn, and carries messages
// to them. The plugin checks what the model gave and puts it to the view, nothing more.
import type { EngineInterface } from 'claude-code';
import { whileInView } from './attention.ts';
import { call, cutText } from './channel.ts';

export const START_TOOL = 'mcp__cm__start_session';
export const SEND_TOOL = 'mcp__cm__send_to_session';
export const LIST_TOOL = 'mcp__cm__list_sessions';
const TOOLS: ReadonlySet<unknown> = new Set([START_TOOL, SEND_TOOL, LIST_TOOL]);

const MAX_TITLE_CHARS = 80;
const MAX_TEXT_CHARS = 20_000;
const MAX_FOLDER_CHARS = 4096;
const MAX_ID_CHARS = 64;
const MAX_LISTED = 32;
const MAX_REASON_CHARS = 300;
const MAX_STATUS_CHARS = 32;

let isOffered = false;

const START_DESCRIPTION =
  'Starts a sub-session: a new, separate Claude Code conversation in this same account, which ' +
  'the person sees in the Claude Manager sidebar nested under this conversation and can open, ' +
  'talk to and stop like any other. It starts from the task (prompt) and the background you give ' +
  'it (context), since it sees nothing of this conversation, and works on its own; each time it ' +
  'finishes a turn, a short report of its last reply comes back here as a message. This ' +
  'conversation and its sub-sessions may share a notes folder outside the repository, for ' +
  'hand-over notes and large findings; the result names it when there is one. ' +
  'Use it to split off a substantial, self-contained piece of work that deserves its own ' +
  'conversation. It is not the Agent tool (a subagent works inside this conversation and only ' +
  'returns a result) and not team (other accounts). Set person_asked to true only when the ' +
  "person's latest message explicitly asked to start a separate session or split the work off. " +
  'Even then Claude Manager starts at most one at once for that message, and none at once in a ' +
  'sub-session; otherwise the person is asked first and the call waits for their answer.';

/** Offers the model the sub-session tools, listed as `mcp__cm__start_session` and so on. */
export async function offerSessionTools($: EngineInterface) {
  await $.tool.register({
    name: 'start_session',
    description: START_DESCRIPTION,
    isDeferred: false,
    inputSchema: {
      type: 'object',
      required: ['title', 'prompt', 'context'],
      properties: {
        title: {
          type: 'string',
          description: `A short title for the sidebar, at most ${MAX_TITLE_CHARS} characters.`,
        },
        prompt: {
          type: 'string',
          description:
            'The task alone: what the new conversation is to do and when it is done. ' +
            'Background goes in context.',
        },
        context: {
          type: 'string',
          description:
            'Background the new conversation needs, because it sees nothing of this one: which ' +
            'memory entries and files to read first; the working environment (folders, how to ' +
            'run and check things); and the hard rules this conversation has been following ' +
            '(language, commit and push rules, subagent limits and the like). Always fill it ' +
            'from what this conversation knows: its memory index, the CLAUDE.md rules it has ' +
            `been following, facts about the environment. At most ${MAX_TEXT_CHARS} characters.`,
        },
        worktree: {
          type: 'boolean',
          description: "Run it in a new git worktree of the folder's repository.",
        },
        folder: {
          type: 'string',
          description: "Absolute folder to work in; this conversation's folder when left out.",
        },
        person_asked: {
          type: 'boolean',
          description:
            "True only when the person's latest message explicitly asked for a separate session.",
        },
      },
    },
  });
  await $.tool.register({
    name: 'send_to_session',
    description:
      'Sends a message to one of the sub-sessions this conversation started, as its next ' +
      'prompt. It waits while that session is busy or the person is typing there, then goes in ' +
      'as an ordinary message.',
    isDeferred: false,
    inputSchema: {
      type: 'object',
      required: ['session', 'message'],
      properties: {
        session: { type: 'string', description: 'The id start_session or list_sessions gave.' },
        message: { type: 'string' },
      },
    },
  });
  await $.tool.register({
    name: 'list_sessions',
    description:
      'Lists the sub-sessions this conversation started that are still open, with their id, ' +
      'title, folder and status.',
    isDeferred: false,
    inputSchema: { type: 'object', properties: {} },
  });
  isOffered = true;
}

/** Whether this call is one of the sub-session tools this session offers. */
export function isSessionTool(tool: unknown): boolean {
  return isOffered && TOOLS.has(tool);
}

interface Verdict {
  decision: string;
  rule?: string;
  hook?: string;
  plugin?: string;
  setting?: string;
  ceiling?: string;
}

/**
 * Claude Code's own ask, for a tool no rule, hook, plugin, option or organization ceiling spoke
 * to: the one the view's card (or the person's own message) stands in for.
 */
export function isDefaultAsk(verdict: Verdict, ceiling: string | undefined): boolean {
  return (
    verdict.decision === 'ask' &&
    verdict.rule === undefined &&
    verdict.hook === undefined &&
    verdict.plugin === undefined &&
    verdict.setting === undefined &&
    verdict.ceiling === undefined &&
    ceiling === undefined
  );
}

/** One line of plain text, no longer than `longest`; null when nothing is left. */
function line(value: unknown, longest: number): string | null {
  if (typeof value !== 'string') return null;
  // biome-ignore lint/suspicious/noControlCharactersInRegex: control characters are what goes.
  const flat = value.replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029]+/g, ' ').trim();
  return flat === '' ? null : cutText(flat, longest);
}

/** A message's text as given, unless it is empty or too long. */
function body(value: unknown): string | null {
  if (typeof value !== 'string' || value.trim() === '' || value.length > MAX_TEXT_CHARS) {
    return null;
  }
  return value;
}

function isFolder(value: string): boolean {
  return (
    value.startsWith('/') &&
    value.length <= MAX_FOLDER_CHARS &&
    // biome-ignore lint/suspicious/noControlCharactersInRegex: a path with one is refused.
    !/[\u0000-\u001f\u007f]/.test(value) &&
    !value.split('/').includes('..')
  );
}

/** The shared notes folder the app names, if it is a plain absolute path; anything else is none. */
function notesFolder(value: unknown): string | null {
  return typeof value === 'string' && isFolder(value) ? value : null;
}

function quoted(value: unknown, longest: number): string {
  return line(value, longest) ?? '';
}

interface Answer {
  decision: string;
  answers?: Record<string, unknown> | null;
  message?: string | null;
}

/** Puts a call to the view and waits for its answer: one HTTP call lasts 30 seconds at most. */
async function askApp(
  $: EngineInterface,
  request: Record<string, unknown>,
  signal: AbortSignal,
): Promise<Answer> {
  const opened: { id: string; decision?: string } = await call($, 'POST', '/permission', request);
  if (opened.decision && opened.decision !== 'pending') return { decision: opened.decision };
  return whileInView(
    (async () => {
      while (true) {
        if (signal.aborted) {
          await call($, 'POST', `/permission/${opened.id}/cancel`, {});
          return { decision: 'cancelled' };
        }
        const answer: Answer = await call($, 'GET', `/permission/${opened.id}`);
        if (answer.decision !== 'pending') return answer;
      }
    })(),
  );
}

type Reply = { result: string } | { deny: string };

function refusal(answer: Answer, fallback: string): Reply {
  return { deny: line(answer.message, MAX_REASON_CHARS) ?? fallback };
}

async function start(
  $: EngineInterface,
  input: Record<string, unknown>,
  signal: AbortSignal,
): Promise<Reply> {
  const title = line(input.title, MAX_TITLE_CHARS);
  const prompt = body(input.prompt);
  const context = body(input.context);
  if (!title) return { deny: 'Give the sub-session a short title.' };
  if (!prompt) {
    return { deny: `Give the sub-session its task as prompt, 1 to ${MAX_TEXT_CHARS} characters.` };
  }
  if (!context) {
    return {
      deny:
        `Give the sub-session its background as context, 1 to ${MAX_TEXT_CHARS} characters: ` +
        'what to read first, the working environment and the rules this conversation follows.',
    };
  }
  if (input.folder !== undefined && (typeof input.folder !== 'string' || !isFolder(input.folder))) {
    return { deny: 'folder must be an absolute path without "..".' };
  }
  const answer = await askApp(
    $,
    {
      kind: 'session',
      tool: START_TOOL,
      input: {
        title,
        prompt,
        context,
        worktree: input.worktree === true,
        folder: typeof input.folder === 'string' ? input.folder : null,
        isAsked: input.person_asked === true,
      },
    },
    signal,
  );
  const said = answer.answers ?? {};
  if (answer.decision === 'allow' && said.outcome === 'started') {
    const id = quoted(said.id, MAX_ID_CHARS);
    const folder = quoted(said.folder, MAX_FOLDER_CHARS);
    const where = said.worktree === true ? ', in a new git worktree of it' : '';
    const notes = notesFolder(said.notes);
    return {
      result:
        `Started the sub-session "${quoted(said.title, MAX_TITLE_CHARS) || title}" (id ${id}) ` +
        `in ${folder}${where}. It works on its own, and the person sees it under this ` +
        'conversation. Each time it finishes a turn, a short report of its last reply comes ' +
        'back here as a message; there is no need to wait or check on it. Reach it with ' +
        'send_to_session, and see how your sub-sessions are doing with list_sessions.' +
        (notes === null
          ? ''
          : ` The shared notes folder for this group of sessions is ${notes} (outside the ` +
            'repository); the sub-session is told of it too. Read its notes there, and leave ' +
            'your own hand-over notes or large findings there instead of pasting them into ' +
            'messages.'),
    };
  }
  if (said.outcome === 'skipped') {
    return {
      result:
        `The person chose Skip: the sub-session "${title}" was not started. Do not start it ` +
        'again unless they ask for it.',
    };
  }
  if (answer.decision === 'cancelled') return { deny: 'The turn was stopped before an answer.' };
  return refusal(answer, 'The chat view could not start the sub-session.');
}

async function send(
  $: EngineInterface,
  input: Record<string, unknown>,
  signal: AbortSignal,
): Promise<Reply> {
  const session = line(input.session, MAX_ID_CHARS + 1);
  const message = body(input.message);
  if (!session || session.length > MAX_ID_CHARS || !/^[\w-]+$/.test(session)) {
    return { deny: 'session must be an id that start_session or list_sessions gave.' };
  }
  if (!message) return { deny: `message must be 1 to ${MAX_TEXT_CHARS} characters.` };
  const answer = await askApp(
    $,
    { kind: 'session_message', tool: SEND_TOOL, input: { session, message } },
    signal,
  );
  const said = answer.answers ?? {};
  if (answer.decision !== 'allow') return refusal(answer, 'The message could not be sent.');
  const title = quoted(said.title, MAX_TITLE_CHARS);
  return {
    result:
      said.outcome === 'delivered'
        ? `Sent to "${title}". Its reply comes back here when it finishes the turn.`
        : `Queued for "${title}": it goes in as soon as that session is free, and its reply ` +
          'comes back here when it finishes the turn.',
  };
}

async function list($: EngineInterface, signal: AbortSignal): Promise<Reply> {
  const answer = await askApp($, { kind: 'sessions', tool: LIST_TOOL, input: {} }, signal);
  if (answer.decision !== 'allow') return refusal(answer, 'The sub-sessions could not be listed.');
  const given = answer.answers?.sessions;
  const rows = (Array.isArray(given) ? given : []).slice(0, MAX_LISTED).flatMap((entry) => {
    if (typeof entry !== 'object' || entry === null) return [];
    const row = entry as Record<string, unknown>;
    const id = line(row.id, MAX_ID_CHARS);
    if (!id) return [];
    const where = quoted(row.folder, MAX_FOLDER_CHARS);
    const worktree = line(row.worktree, MAX_TITLE_CHARS);
    return [
      `- ${id}: "${quoted(row.title, MAX_TITLE_CHARS)}" — ${quoted(row.status, MAX_STATUS_CHARS)}` +
        `${where ? `, in ${where}` : ''}${worktree ? ` (worktree ${worktree})` : ''}`,
    ];
  });
  const notes = notesFolder(answer.answers?.notes);
  const listed =
    rows.length === 0
      ? 'This conversation has no open sub-sessions.'
      : `Open sub-sessions of this conversation:\n${rows.join('\n')}`;
  return {
    result:
      notes === null
        ? listed
        : `${listed}\nShared notes folder for this group of sessions (outside the repository): ${notes}`,
  };
}

/** Answers a call of one of the sub-session tools. Only the main conversation may start or send. */
export async function answerSessionCall(
  $: EngineInterface,
  tool: unknown,
  input: Record<string, unknown>,
  agent: unknown,
  signal: AbortSignal,
): Promise<Reply> {
  if (agent !== undefined && tool !== LIST_TOOL) {
    return { deny: 'Only the main conversation can start or reach sub-sessions.' };
  }
  try {
    if (tool === LIST_TOOL) return await list($, signal);
    return tool === START_TOOL ? await start($, input, signal) : await send($, input, signal);
  } catch {
    return { deny: 'The Claude Manager chat view could not be reached.' };
  }
}
