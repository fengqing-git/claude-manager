// The MCP servers the session knows and how each stands, for the chat view's usage panel. The
// engine names each server it joins (`mcp.connect`), the bridge names the ones the configuration
// holds, and `$.mcp.connect` says how each stands without dialing it. A reconnect is the CLI's own
// `/mcp reconnect`, run as the person would type it.
import type { EngineInterface, On, Origin } from 'claude-code';
import { cutText, hasLink, push } from './channel.ts';
import { runPrinting } from './printed.ts';

const MAX_SERVERS = 64;
const MAX_NAME_CHARS = 200;
const MAX_ERROR_CHARS = 1000;
const MAX_TEXT_CHARS = 300;
/** A server that has not said how it stands by then is still connecting. */
const STATUS_WAIT_MS = 1500;
/** Changes come in bursts (a reconnect, a server's tools going): one reading after them. */
const SETTLE_MS = 800;
const PENDING_POLL_MS = 3000;
const MAX_PENDING_POLLS = 40;
const CONTROL = /\p{Cc}/u;
/** Where the bridge found a server configured; anything else it says is dropped. */
const SOURCES: ReadonlySet<string> = new Set(['cm', 'host', 'user', 'local', 'project', 'session']);

type Status =
  | 'connected'
  | 'pending'
  | 'failed'
  | 'needs_auth'
  | 'disabled'
  | 'unapproved'
  | 'blocked';

const REFUSALS: Readonly<Record<string, Status>> = {
  failed: 'failed',
  auth: 'needs_auth',
  disabled: 'disabled',
  unapproved: 'unapproved',
  policy: 'blocked',
};

interface Server {
  name: string;
  status: Status;
  source: string | null;
  tools: number | null;
  error: string;
}

/** The servers the engine joined, by name: true for one a plugin provides. */
const joined = new Map<string, boolean>();
/** Where the bridge last found each configured server. */
let configured = new Map<string, string>();
/** What the view was last told; a session with no servers is not worth a word until it asks. */
let told = '[]';
let lane: Promise<void> = Promise.resolve();
let isQueued = false;
let isAsked = false;
let isSettling = false;
let pendingPolls = 0;
let isPollDue = false;

function serverName(value: unknown): string | null {
  return typeof value === 'string' &&
    value.length > 0 &&
    value.length <= MAX_NAME_CHARS &&
    !CONTROL.test(value)
    ? value
    : null;
}

/** As the CLI spells a server in its tools' names (`claude.ai Gmail` → `claude_ai_Gmail`). */
function toolPrefix(name: string): string {
  return `mcp__${name.replace(/[^A-Za-z0-9_-]/g, '_')}__`;
}

/** This plugin, as a provider names it: `cm`, `cm@inline` from `--plugin-dir`, `cm@claude-manager`. */
function isOwn($: EngineInterface, provider: Origin): boolean {
  return provider.plugin === $.plugin.name || provider.plugin.startsWith(`${$.plugin.name}@`);
}

/**
 * The engine is about to join `server`, at the session's start or on a reconnect. This plugin's
 * own tools join as a server too: that is no server of the person's.
 */
function noteJoin($: EngineInterface, server: string, provider: Origin) {
  const name = serverName(server);
  if (name === null || isOwn($, provider)) return;
  if (!joined.has(name) && joined.size >= MAX_SERVERS) return;
  joined.set(name, !provider.plugin.startsWith('mcp:'));
  if (hasLink()) settleThenRead($);
}

/** What the bridge found in the configuration: each server's name and where it is set. */
function noteConfigured(list: unknown) {
  if (!Array.isArray(list)) return;
  const found = new Map<string, string>();
  for (const item of list.slice(0, MAX_SERVERS)) {
    const name = serverName(item?.name);
    if (name !== null && typeof item.source === 'string' && SOURCES.has(item.source)) {
      found.set(name, item.source);
    }
  }
  configured = found;
}

function sourceOf(name: string): string | null {
  if (joined.get(name) === true) return 'plugin';
  if (name.startsWith('claude.ai ')) return 'claudeai';
  return configured.get(name) ?? null;
}

async function toolCounts($: EngineInterface, names: readonly string[]) {
  const counts = new Map<string, number>(names.map((name) => [name, 0]));
  const prefixes = names
    .map((name) => ({ name, prefix: toolPrefix(name) }))
    .sort((a, b) => b.prefix.length - a.prefix.length);
  for (const tool of await $.tool.list()) {
    if (!tool.mcp) continue;
    const owner = prefixes.find(({ prefix }) => tool.name.startsWith(prefix));
    if (owner) counts.set(owner.name, (counts.get(owner.name) ?? 0) + 1);
  }
  return counts;
}

/** How each server stands; one the session does not list is left out. */
async function readServers($: EngineInterface): Promise<Server[]> {
  const names = [...new Set([...joined.keys(), ...configured.keys()])].slice(0, MAX_SERVERS);
  const late = $.clock.sleep(STATUS_WAIT_MS).then(() => 'late' as const);
  const answers = await Promise.all(
    names.map((name) =>
      Promise.race([$.mcp.connect(name).catch(() => null), late]).then((answer) => ({
        name,
        answer,
      })),
    ),
  );
  const counts = await toolCounts($, names).catch(() => new Map<string, number>());
  return answers.flatMap(({ name, answer }): Server[] => {
    if (answer === null) return [];
    const base = { name, source: sourceOf(name), error: '' };
    if (answer === 'late') return [{ ...base, status: 'pending', tools: null }];
    if (answer.isConnected) {
      return [{ ...base, status: 'connected', tools: counts.get(name) ?? null }];
    }
    const status = REFUSALS[answer.reason];
    if (status === undefined) return [];
    const error = cutText(String(answer.message ?? '').trim(), MAX_ERROR_CHARS);
    return [{ ...base, status, tools: null, error }];
  });
}

async function report($: EngineInterface, isAnswer: boolean) {
  if (!hasLink()) return;
  const servers = await readServers($);
  const text = JSON.stringify(servers);
  if (isAnswer || text !== told) {
    told = text;
    push({ kind: 'mcp', servers });
  }
  const isPending = servers.some((server) => server.status === 'pending');
  pendingPolls = isPending ? pendingPolls + 1 : 0;
  if (isPending && pendingPolls <= MAX_PENDING_POLLS && !isPollDue) {
    isPollDue = true;
    void $.clock.sleep(PENDING_POLL_MS).then(() => {
      isPollDue = false;
      return readMcp($);
    });
  }
}

/**
 * Reads how the servers stand and tells the view when that changed, or always when it asked.
 * Readings go one at a time, and those asked for meanwhile become one.
 */
export function readMcp($: EngineInterface, asked = false): Promise<void> {
  isAsked ||= asked;
  if (isQueued) return lane;
  isQueued = true;
  lane = lane
    .then(() => {
      isQueued = false;
      const isAnswer = isAsked;
      isAsked = false;
      return report($, isAnswer);
    })
    .catch((error: unknown) => {
      $.ui.log(`cm: no MCP reading: ${cutText(String(error), 200)}`, { to: 'debug' });
    });
  return lane;
}

/** Something about the servers may have changed: one reading once it settles. */
export function settleThenRead($: EngineInterface) {
  if (isSettling) return;
  isSettling = true;
  void $.clock.sleep(SETTLE_MS).then(() => {
    isSettling = false;
    return readMcp($);
  });
}

/** The view opened its panel: what the bridge found configured, then a reading for it. */
export function answerMcp($: EngineInterface, list: unknown) {
  noteConfigured(list);
  return readMcp($, true);
}

/**
 * Runs `/mcp reconnect <server>` (or `all`, every server that failed or waits on sign-in) for the
 * view, which waits until the session is idle, and answers with the CLI's words. Only a server
 * the session knows is named to the CLI.
 */
export async function reconnectMcp($: EngineInterface, requestId: string, server: string) {
  const name = serverName(server);
  const isKnown = name === 'all' || (name !== null && (joined.has(name) || configured.has(name)));
  const text = isKnown ? (await runPrinting($, 'mcp', `reconnect ${name}`)).trim() : '';
  push({
    kind: 'mcp_reconnect',
    requestId,
    server: cutText(server, MAX_NAME_CHARS),
    text: cutText(text, MAX_TEXT_CHARS),
  });
  await readMcp($, true);
}

/**
 * Follows what changes how the servers stand: the engine joining one (a reconnect among them),
 * the session's tools changing as a server comes or goes, and a `/mcp` typed in the terminal; each
 * main turn's end reads them as well. Each hook only looks: it passes its event on as it came.
 */
export function registerMcp(on: On) {
  // The engine joins the configured servers before the bridge answers: their names are kept here
  // in any session, and nothing else is done until there is a link.
  on('mcp.connect', ($, e, next) => {
    if (next.origin.plugin === 'engine') noteJoin($, e.server, e.provider);
    return next(e);
  });

  on('tool.list', async ($, e, next) => {
    const listed = await next(e);
    if (hasLink()) settleThenRead($);
    return listed;
  });

  on('command.run', { command: 'mcp' }, async ($, e, next) => {
    const result = await next(e);
    const isOwnRun = e.origin.kind === 'plugin' && e.origin.name === $.plugin.name;
    if (hasLink() && !isOwnRun) settleThenRead($);
    return result;
  });
}
