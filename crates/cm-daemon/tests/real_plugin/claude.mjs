// Plays Claude Code around the real `cm` plugin, for tests/remote_chats/real_plugin.rs: started
// as the account's `claude` (`SCRIPTED_CLAUDE`) with the command line the daemon gives it, it
// loads the hooks module from `--plugin-dir` and raises the plugin events and classic hook events
// a session raises, shaped as the plugin's own types and tests have them. The plugin then talks to
// the real bridge over the socket `CM_RENDEZVOUS` names, as it would in an account's Linux.
//
// Usage: node claude.mjs <control folder> <Linux root> <claude's arguments…>
//
// The Linux root is the folder that stands for the account's `/`: its managed settings
// (`etc/claude-code/managed-settings.json` and `managed-settings.d/*.json`) are the session's
// `policy` source. While they hold anything, the session has managed settings, and Claude Code's
// own security plugin seats itself outermost and sends the classic hook events (`classic.*`) past
// the plugins of the user tier, where `--plugin-dir` puts this one (`docs/organizations.md`).
//
// What it keeps in the control folder, for run N (one a relaunch starts is N + 1):
// - `claude-N.args`: its arguments, as JSON.
// - `claude-N.outcomes.jsonl`: each tool call's end: `{ tool, ran }` with the input it ran on,
//   `{ tool, denied }`, or `{ tool, dialog: true }` when it left the call to its own dialog in
//   the terminal, which `1` or Enter typed there then allows.
// - `claude-N.log`: what went wrong in it.
//
// A prompt typed in the terminal (filled by the plugin, then Enter) starts a turn whose one tool
// call the prompt names: `question` (AskUserQuestion), `plan` (ExitPlanMode) or `touch` (Bash).
// `/model` draws the model dialog as claude.pl does, until Esc.
//
// How it decides a call, the model of Claude Code this test holds the plugin to: the plugin's
// `tool.call` hook wraps the call; beneath it the classic PreToolUse hooks run first (an allow
// with `updatedInput` runs the call, a deny refuses it), then the engine's own verdict
// (`tool.check`); an ask goes to the mode (auto's classifier allows any call that needs no person,
// AskUserQuestion and ExitPlanMode always need one), then to the classic PermissionRequest hooks,
// and last to the dialog in the terminal, announced as a `permission_prompt` notification.
//
// The monitored seat's reminder band (`hooks/renewal.tsx`, JSX that Node does not load) is stood in
// for by a module with the same exported functions, which do nothing; it only draws `ui.render`.
//
// Each classic hook gets `next.budget` (`ms`, `remainingMs`) and is held to it as Claude Code
// 2.1.330 held the plugin's: wall-clock, its calls to the mods API included, its time inside
// `next` left out. One that runs past it is skipped (`cm: <event> hook skipped: ran past its <n>s
// budget` in the log, `{ skipped: <event> }` in the outcomes): its registration's `.catch` handler
// hears of it (`next.error.kind` is `timeout`, or `throw` for a hook that threw) and gets one
// second, and the event goes on beneath as if the hook had passed it on. The budget is
// `CM_TEST_HOOK_BUDGET_MS`, else 1200 s. Ctrl-S typed in the terminal freezes every later
// `$.http.fetch` of the plugin's for good, as a hook that hangs or was skipped stops asking the
// bridge anything; its pid is in `claude-N.pid`.
import {
  appendFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  writeFileSync,
} from 'node:fs';
import { request } from 'node:http';
import { register as registerLoader } from 'node:module';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const CLI_VERSION = '2.1.330';
const FETCH_LIMIT_MS = 30_000;
const BUDGET_MS = Number(process.env.CM_TEST_HOOK_BUDGET_MS) || 1_200_000;
/** What a registration's `.catch` handler is given. */
const CATCH_MS = 1000;

const [ctl, linux, ...args] = process.argv.slice(2);
// Asked on a stream of JSON what it offers, it is no run: it knows no such request.
if (args.includes('stream-json')) process.exit(1);
let run = 1;
while (existsSync(join(ctl, `claude-${run}.args`)) || !claim(run)) run += 1;
writeFileSync(join(ctl, `claude-${run}.args`), JSON.stringify(args));
writeFileSync(join(ctl, `claude-${run}.pid`), String(process.pid));

function claim(number) {
  try {
    mkdirSync(join(ctl, `claim-${number}`));
    return true;
  } catch {
    return false;
  }
}

function log(text) {
  appendFileSync(join(ctl, `claude-${run}.log`), `${text}\n`);
}

function outcome(entry) {
  appendFileSync(join(ctl, `claude-${run}.outcomes.jsonl`), `${JSON.stringify(entry)}\n`);
}

function flag(name) {
  const at = args.indexOf(name);
  return at >= 0 ? args[at + 1] : undefined;
}

const pluginDir = flag('--plugin-dir');
const settings = JSON.parse(flag('--settings') ?? '{}');
const session = flag('--session-id') ?? flag('--resume') ?? '00000000-0000-4000-8000-000000000000';
const env = { ...(settings.env ?? {}) };
const cwd = process.cwd();
let mode = args.includes('--dangerously-skip-permissions')
  ? 'bypassPermissions'
  : (flag('--permission-mode') ?? 'default');

// Screen and keys, as claude.pl draws them: the daemon reads the mode off the footer.
const FOOTERS = {
  default: '? for shortcuts',
  acceptEdits: '⏵⏵ accept edits on (shift+tab to cycle)',
  plan: '⏸ plan mode on (shift+tab to cycle)',
  auto: '⏵⏵ auto mode on (shift+tab to cycle)',
  bypassPermissions: '⏵⏵ bypass permissions on (shift+tab to cycle)',
};
const CYCLE = ['default', 'acceptEdits', 'plan', 'auto'];
const RULE = '─'.repeat(40);
let box = '';
/** Settles the terminal's own dialog: true when the person allowed in it. */
let dialog = null;

function draw() {
  process.stdout.write(`\x1b[H\x1b[2J${RULE}\r\n❯ ${box}\r\n${RULE}\r\n  ${FOOTERS[mode] ?? ''}`);
}

/** `/model`'s dialog, as claude.pl draws it. */
function drawModels() {
  process.stdout.write(
    '\x1b[H\x1b[2J❯ /model\r\n\r\n Select model\r\n' +
      ' Switch between Claude models. Your pick becomes the default for new sessions.\r\n\r\n' +
      ' ❯ 1. Default (recommended) ✔  Use the default model (currently Opus 5.5)\r\n' +
      '   2. Opus                     Opus 5.5 · Best for everyday, complex tasks\r\n' +
      '   3. Sonnet                   Sonnet 5.5 · Efficient for routine tasks\r\n\r\n' +
      ' Enter to set as default · s to set this session only · Esc to cancel',
  );
}

function drawDialog(tool, input) {
  const subject = typeof input.command === 'string' ? input.command : tool;
  process.stdout.write(
    `\x1b[H\x1b[2J\r\n ${tool}\r\n\r\n   ${subject}\r\n\r\n Do you want to proceed?\r\n` +
      ' ❯ 1. Yes\r\n   2. No, and tell Claude what to do differently (esc)\r\n',
  );
}

// The hooks module and the events it hooks.
const hooks = new Map();

function on(name, matcherOrHook, maybeHook) {
  const hook = typeof matcherOrHook === 'function' ? matcherOrHook : maybeHook;
  const matcher = typeof matcherOrHook === 'function' ? null : matcherOrHook;
  if (!hooks.has(name)) hooks.set(name, []);
  const entry = { matcher, hook, onError: null };
  hooks.get(name).push(entry);
  return {
    catch(handler) {
      entry.onError = handler;
      return this;
    },
  };
}

function matches(matcher, e) {
  return matcher === null || Object.entries(matcher).every(([key, value]) => e?.[key] === value);
}

const ENGINE = { plugin: 'engine', tier: 'core' };
const OWN = { plugin: 'cm', tier: 'user' };

/** The managed settings of the account's Linux, merged as Claude Code merges its drop-ins. */
function readPolicy() {
  const folder = join(linux, 'etc', 'claude-code');
  const files = [join(folder, 'managed-settings.json')];
  const drops = join(folder, 'managed-settings.d');
  if (existsSync(drops)) {
    for (const name of readdirSync(drops).sort()) {
      if (name.endsWith('.json') && !name.startsWith('.')) files.push(join(drops, name));
    }
  }
  const policy = {};
  for (const file of files.filter((path) => existsSync(path))) {
    Object.assign(policy, JSON.parse(readFileSync(file, 'utf8')));
  }
  return policy;
}

const policy = readPolicy();
const isManaged = Object.keys(policy).length > 0;

/** The classic hook events Claude Code's security plugin sends past this plugin. */
function isClassicPast(name) {
  return isManaged && name.startsWith('classic.');
}

/** Raises `name` through the plugin's hooks, outermost first; `bottom` is what lies beneath. */
function raise(name, e, bottom, origin = ENGINE, signal = new AbortController().signal) {
  if (isClassicPast(name)) return bottom(e);
  const chain = (hooks.get(name) ?? []).filter((entry) => matches(entry.matcher, e));
  const step = (index, given) => {
    if (index >= chain.length) return bottom(given);
    const next = (passed) => step(index + 1, passed ?? given);
    next.signal = signal;
    next.origin = origin;
    next.to = (passed) => bottom(passed ?? given);
    if (!name.startsWith('classic.')) return chain[index].hook($, given, next);
    return held(name, chain[index], given, next, () => step(index + 1, given));
  };
  return step(0, e);
}

/** Gives a registration's `.catch` handler what went wrong, and a second at most. */
async function caught(name, entry, given, next, kind) {
  if (!entry.onError) return;
  const told = Object.assign((passed) => next(passed ?? given), {
    error: { kind },
    signal: next.signal,
    origin: next.origin,
  });
  const handled = Promise.resolve()
    .then(() => entry.onError($, given, told))
    .catch((error) => log(`${name} catch: ${error?.stack ?? error}`));
  let isLate = false;
  await Promise.race([
    handled,
    new Promise((resolve) =>
      setTimeout(() => {
        isLate = true;
        resolve();
      }, CATCH_MS),
    ),
  ]);
  if (isLate) log(`${name} catch ran past its 1s`);
}

/** One classic hook, held to its budget: what it answers, or the event passed on if skipped. */
function held(name, entry, given, next, skip) {
  let spent = 0;
  let since = Date.now();
  let inNext = 0;
  const budget = {
    ms: BUDGET_MS,
    get remainingMs() {
      return BUDGET_MS - spent - (inNext === 0 ? Date.now() - since : 0);
    },
  };
  const counted = (passed) => {
    if (inNext === 0) spent += Date.now() - since;
    inNext += 1;
    return Promise.resolve(next(passed)).finally(() => {
      inNext -= 1;
      if (inNext === 0) since = Date.now();
    });
  };
  Object.assign(counted, { signal: next.signal, origin: next.origin, to: next.to, budget });
  return new Promise((resolve) => {
    let isSettled = false;
    const settle = (value) => {
      if (isSettled) return false;
      isSettled = true;
      clearInterval(watch);
      resolve(value);
      return true;
    };
    const watch = setInterval(() => {
      if (isSettled || inNext > 0 || budget.remainingMs > 0) return;
      isSettled = true;
      clearInterval(watch);
      log(`cm: ${name} hook skipped: ran past its ${BUDGET_MS / 1000}s budget`);
      outcome({ skipped: name });
      caught(name, entry, given, next, 'timeout').then(() => resolve(skip()));
    }, 20);
    Promise.resolve()
      .then(() => entry.hook($, given, counted))
      .then(settle, (error) => {
        if (isSettled) return;
        isSettled = true;
        clearInterval(watch);
        log(`cm: ${name} hook threw: ${error?.stack ?? error}`);
        caught(name, entry, given, next, 'throw').then(() => resolve(skip()));
      });
  });
}

/** Ctrl-S froze the plugin's calls: none answers from then on. */
let isFrozen = false;

/** `$.http.fetch` as fetch sends it: a string body with its length, not in chunks. */
function fetchOver(url, init = {}) {
  if (isFrozen) return new Promise(() => {});
  return new Promise((resolve, reject) => {
    const target = new URL(url);
    const headers = { ...(init.headers ?? {}) };
    if (init.body !== undefined) headers['content-length'] = Buffer.byteLength(init.body);
    const sent = request(
      {
        socketPath: init.socketPath,
        path: target.pathname + target.search,
        method: init.method ?? 'GET',
        headers,
        timeout: FETCH_LIMIT_MS,
      },
      (response) => {
        const chunks = [];
        response.on('data', (chunk) => chunks.push(chunk));
        response.on('end', () => {
          const status = response.statusCode ?? 0;
          resolve({
            status,
            ok: status < 400,
            headers: response.headers,
            text: Buffer.concat(chunks).toString('utf8'),
          });
        });
        response.on('error', reject);
      },
    );
    sent.on('timeout', () => sent.destroy(new Error('timed out')));
    sent.on('error', reject);
    if (init.body !== undefined) sent.write(init.body);
    sent.end();
  });
}

function refused(what) {
  return () => Promise.reject(new Error(`${what} is not played here`));
}

function timer(handle, clear) {
  return {
    cancel: () => clear(handle),
  };
}

const usage = {
  context: { usedTokens: 1000, maxTokens: 200_000, percentage: 0 },
  rateLimits: [],
  cost: { usd: 0 },
};

const $ = {
  plugin: { name: 'cm' },
  env: {
    get: async (name) => raise('env.get', { name }, () => env[name], OWN),
    set: async (name, value) => {
      env[name] = value;
    },
  },
  fs: {
    read: async (path) => readFileSync(path, 'utf8'),
    exists: async (path) => existsSync(path),
    // No seat here is monitored: the marker is never found.
    stat: refused('fs.stat'),
  },
  http: { fetch: fetchOver },
  process: { run: refused('process.run') },
  session: {
    version: async () => ({ version: CLI_VERSION }),
    model: async () => 'claude-opus-5-5',
    id: async () => session,
    cwd: async () => cwd,
    usage: async () => usage,
    messages: async () => [],
  },
  settings: {
    read: async ({ key, source } = {}) => {
      const from = source === 'policy' || source === undefined ? policy : {};
      return key === undefined ? from : from[key];
    },
  },
  clock: {
    now: async () => Date.now(),
    sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
    after: (ms, act) => timer(setTimeout(act, ms), clearTimeout),
    every: (ms, act) => {
      const handle = setInterval(act, ms);
      handle.unref();
      return timer(handle, clearInterval);
    },
  },
  tool: {
    register: async (tool) => ({ tool: `mcp__cm__${tool.name}` }),
    list: async () => [],
    call: refused('tool.call'),
  },
  prompt: {
    read: async () => ({ text: box }),
    fill: async ({ text, mode: how }) => {
      box = how === 'append' ? `${box}${text}` : text;
      draw();
      return { isFilled: true };
    },
    submit: refused('prompt.submit'),
  },
  turn: { abort: async () => {} },
  command: { run: refused('command.run'), list: async () => [] },
  config: { list: async () => [] },
  mcp: { connect: refused('mcp.connect') },
  ui: {
    log: (text) => log(String(text)),
    toast: () => {},
    invalidate: () => {},
    resolve: () => ({}),
  },
};

// What each prompt has Claude call.
const QUESTION = {
  question: 'Which database?',
  header: 'Database',
  multiSelect: false,
  options: [
    { label: 'Postgres', description: 'The one in production.' },
    { label: 'SQLite', description: 'A file on disk.' },
  ],
};
const TOUCH_RULE = {
  type: 'addRules',
  rules: [{ toolName: 'Bash', ruleContent: 'touch notes.txt' }],
  behavior: 'allow',
  destination: 'localSettings',
};

function callFor(prompt) {
  if (prompt.includes('question')) return { tool: 'AskUserQuestion', input: { questions: [QUESTION] } };
  if (prompt.includes('plan')) return { tool: 'ExitPlanMode', input: { plan: '# Plan\n\n1. Write notes.txt' } };
  if (prompt.includes('touch')) {
    return {
      tool: 'Bash',
      input: { command: 'touch notes.txt', description: 'Create notes.txt' },
      suggestions: [TOUCH_RULE],
    };
  }
  return null;
}

/** Tools that always wait on the person, whatever the mode. */
const PROMPTS = new Set(['AskUserQuestion', 'ExitPlanMode']);

function classic(name, fields) {
  return {
    session_id: session,
    transcript_path: join(cwd, '.transcript.jsonl'),
    cwd,
    permission_mode: mode,
    hook_event_name: name,
    ...fields,
  };
}

function inputOf(call) {
  const { tool: _tool, tool_use_id: _id, ...input } = call;
  return input;
}

function ran(tool, input) {
  outcome({ tool, ran: input });
  return { result: { ...input }, text: `${tool} ran.`, isError: false };
}

function deny(tool, reason) {
  outcome({ tool, denied: reason });
  return { deny: reason, isError: true, text: reason };
}

/** Beneath the plugin's `tool.call`: the hooks, the verdict, the mode, the dialog. */
async function decide(call, suggestions) {
  const { tool } = call;
  const pre = await raise('classic.PreToolUse', call, () => ({}));
  if (pre.deny !== undefined) return deny(tool, pre.deny);
  if (pre.allow === true) return ran(tool, pre.updatedInput ?? inputOf(call));
  if (pre.ask === undefined) {
    const check = { tool, tool_use_id: call.tool_use_id, input: inputOf(call) };
    const verdict = await raise('tool.check', check, () => ({ decision: 'ask' }));
    if (verdict.decision === 'deny') return deny(tool, 'Denied by a rule.');
    if (verdict.decision === 'allow') return ran(tool, inputOf(call));
    const isSettledByMode =
      mode === 'bypassPermissions' || (mode === 'auto' && !PROMPTS.has(tool));
    if (isSettledByMode) return ran(tool, inputOf(call));
  }
  const asked = await raise(
    'classic.PermissionRequest',
    classic('PermissionRequest', {
      tool_name: tool,
      tool_input: inputOf(call),
      permission_suggestions: suggestions,
    }),
    () => ({}),
  );
  const decision = asked.decision;
  if (decision?.behavior === 'allow') return ran(tool, decision.updatedInput ?? inputOf(call));
  if (decision?.behavior === 'deny') return deny(tool, decision.message ?? 'Denied.');
  if (asked.block !== undefined) return deny(tool, asked.block);
  outcome({ tool, dialog: true });
  // Takes keys as soon as it shows: a test types once it reads the question.
  const answered = new Promise((resolve) => {
    dialog = resolve;
  });
  drawDialog(tool, inputOf(call));
  await raise(
    'classic.Notification',
    classic('Notification', {
      notification_type: 'permission_prompt',
      message: `Claude needs your permission to use ${tool}`,
    }),
    () => ({}),
  );
  const isAllowed = await answered;
  draw();
  return isAllowed ? ran(tool, inputOf(call)) : deny(tool, 'The person said no in the terminal.');
}

let turns = 0;
let isBusy = false;
/** Closes the open `/model` dialog. */
let menu = null;

/** `/model` typed in the box: its dialog until Esc, through the plugin's `command.run`. */
async function command(name) {
  await raise('command.run', { command: name, args: '', origin: { kind: 'composer' } }, async () => {
    drawModels();
    await new Promise((resolve) => {
      menu = resolve;
    });
    return { text: 'Kept model as Default (recommended)' };
  });
  draw();
}

async function* said(text) {
  yield { kind: 'text', index: 0, text };
  yield { kind: 'stop', usage: { output_tokens: 3 } };
}

async function turn(prompt) {
  isBusy = true;
  turns += 1;
  const turnId = `turn-${run}-${turns}`;
  await raise('prompt.submit', { text: prompt, origin: { kind: 'composer' }, isMeta: false, attachments: [] }, () => ({}));
  await raise('classic.UserPromptSubmit', classic('UserPromptSubmit', { prompt }), () => ({}));
  await raise('turn.start', { turnId }, () => ({}));
  const steps = raise('turn.step', { turnId, index: 0, model: 'claude-opus-5-5', effort: 'high' }, () =>
    said('On it.'),
  );
  for await (const _chunk of steps) {
    // The plugin passes each piece on as it mirrors it.
  }
  const wanted = callFor(prompt);
  if (wanted) {
    const call = { tool: wanted.tool, tool_use_id: `toolu_${run}_${turns}`, ...wanted.input };
    await raise('tool.call', call, (given) => decide(given, wanted.suggestions ?? []));
  }
  await raise('turn.complete', { turnId, reason: 'answer', answer: '', durationMs: 5 }, () => ({}));
  await raise('classic.Stop', classic('Stop', { stop_hook_active: false, background_tasks: [] }), () => ({}));
  isBusy = false;
  draw();
}

function typed(text) {
  let rest = text;
  while (rest.length > 0) {
    const pasted = /^\x1b\[200~([\s\S]*?)\x1b\[201~/.exec(rest);
    if (pasted) {
      box += pasted[1];
      rest = rest.slice(pasted[0].length);
      draw();
      continue;
    }
    if (rest.startsWith('\x13')) {
      isFrozen = true;
      rest = rest.slice(1);
      continue;
    }
    if (rest.startsWith('\x1b[Z')) {
      mode = CYCLE[(CYCLE.indexOf(mode) + 1) % CYCLE.length];
      rest = rest.slice(3);
      draw();
      continue;
    }
    const key = rest[0];
    rest = rest.slice(1);
    if (menu && key === '\x1b') {
      const close = menu;
      menu = null;
      close();
    } else if (menu) {
      // The model dialog takes nothing else here.
    } else if (dialog && (key === '1' || key === '\r')) {
      const settle = dialog;
      dialog = null;
      settle(true);
    } else if (dialog && (key === '2' || key === '\x1b')) {
      const settle = dialog;
      dialog = null;
      settle(false);
    } else if (key === '\r' && !isBusy && /^\/model\s*$/.test(box)) {
      box = '';
      command('model').catch((error) => log(`/model: ${error?.stack ?? error}`));
    } else if (key === '\r' && !isBusy && box.trim() !== '') {
      const prompt = box;
      box = '';
      turn(prompt).catch((error) => log(`turn: ${error?.stack ?? error}`));
    }
  }
}

async function main() {
  if (!pluginDir) throw new Error('no --plugin-dir');
  const band = readFileSync(join(pluginDir, 'hooks', 'renewal.tsx'), 'utf8');
  const stand = [...band.matchAll(/^export function (\w+)/gm)]
    .map(([, name]) => `export function ${name}() {}`)
    .join('\n');
  registerLoader(
    `data:text/javascript,${encodeURIComponent(`
      export async function load(url, context, next) {
        if (!url.endsWith('/hooks/renewal.tsx')) return next(url, context);
        return { format: 'module', shortCircuit: true, source: ${JSON.stringify(stand)} };
      }`)}`,
  );
  const manifest = JSON.parse(readFileSync(join(pluginDir, 'hooks', 'hooks.json'), 'utf8'));
  for (const module of manifest.modules) {
    const loaded = await import(pathToFileURL(join(pluginDir, 'hooks', module)).href);
    loaded.register(on);
  }
  if (process.stdin.isTTY) process.stdin.setRawMode(true);
  process.stdin.setEncoding('utf8');
  process.stdin.on('data', typed);
  process.stdin.on('end', () => process.exit(0));
  process.stdin.on('error', () => process.exit(0));
  // A test that failed takes its control folder away, and may still hold the terminal open.
  setInterval(() => {
    if (!existsSync(ctl)) process.exit(0);
  }, 500);
  draw();
  await raise('session.start', { cwd, surface: 'cli', isInteractive: true, source: 'startup' }, (e) => ({
    cwd: e.cwd,
  }));
  await raise('classic.SessionStart', classic('SessionStart', { source: 'startup' }), () => ({}));
}

main().catch((error) => {
  log(`start: ${error?.stack ?? error}`);
  process.exit(1);
});
