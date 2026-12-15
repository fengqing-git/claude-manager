import type {
  DevLogLine,
  DevLogs,
  InstalledPlugin,
  PluginDenial,
  PluginEventSeen,
  PluginLogLevel,
  PluginUsage,
} from '../types';
import type { MockRuntime } from './runtime';

const SECOND = 1_000;
const MINUTE = 60 * SECOND;
const MEBIBYTE = 1_048_576;

/** `MAX_DEV_LOG_LINES` in cm-proto: the most lines one answer holds. */
const MOST_ANSWERED = 1_000;
/** The newest lines the daemon keeps of each plugin's log. */
const KEPT = 2_000;
const SEEDED = 60;
/** What a plugin that writes a lot wrote, of which only the newest are kept. */
const SEEDED_CHATTY = 2_400;
/** About how often a running plugin writes in the live preview. */
const WRITE_EVERY = 1_200;
/** The most lines one look adds, however long nobody looked. */
const MOST_AT_ONCE = 50;
/** `MAX_PLUGIN_USAGE_EVENTS` in cm-proto. */
const EVENTS = 50;
const RESTARTED_AGO = 42 * MINUTE;
const RESTART_REASON = 'exited with code 101: panicked at src/lib.rs:88:5';
const MEMORY_LIMIT = 268_435_456;
const BUSY_LIMIT_MS = 30_000;

/** What a page would show as markup if it ever took a log's text for HTML. */
export const MARKUP_LINE = '<b>not bold</b> & <script>alert(1)</script>';

const STATE = {
  accounts: [
    { id: 'work', used: 0.62, resetsAt: '2026-12-12T15:00:00Z', plan: 'max' },
    { id: 'personal', used: 0.18, resetsAt: '2026-12-13T02:00:00Z', plan: 'pro' },
    { id: 'research', used: 0.87, resetsAt: '2026-12-12T19:30:00Z', plan: 'max' },
  ],
  tookMs: 212,
  next: 'in 60 s',
};

/** A plugin writing out its state: one line of about 300 characters. */
export const LONG_LINE = `state after refresh: ${JSON.stringify(STATE)}`;

interface MethodCount {
  method: string;
  calls: number;
  /** Calls added at each look while it runs. */
  grows: number;
  denied: PluginDenial[];
  rateLimited: number;
}

const METHODS: readonly MethodCount[] = [
  { method: 'accounts.list', calls: 128, grows: 3, denied: [], rateLimited: 0 },
  { method: 'accounts.usage', calls: 96, grows: 2, denied: [], rateLimited: 0 },
  {
    method: 'http.fetch',
    calls: 54,
    grows: 1,
    denied: [{ reason: 'denied:host', count: 3 }],
    rateLimited: 0,
  },
  { method: 'account.usage', calls: 41, grows: 1, denied: [], rateLimited: 0 },
  {
    method: 'chats.list',
    calls: 9,
    grows: 0,
    denied: [{ reason: 'denied:permission', count: 9 }],
    rateLimited: 0,
  },
  { method: 'notify.send', calls: 6, grows: 0, denied: [], rateLimited: 2 },
];

/** Processor use at each look, in percent. */
const CPU = [1.6, 2.4, 1.1, 3.2, 1.8, 0.9, 2.1];
/** Memory above 41 MiB at each look, in 64 KiB. */
const MEMORY = [0, 3, 1, 5, 2, 6, 4];
const EVENT_KINDS = ['account.usage', 'instance.status', 'accounts.changed', 'chat.listChanged'];

interface PluginLog {
  lines: DevLogLine[];
  next: number;
  /** Until when the live preview had it write. */
  writtenTo: number;
}

interface UsageCount {
  looks: number;
  /** When it last ran, for the events it got. */
  ranAt: number;
  /** Only what ran for a while has stopped by itself once. */
  restartAt: string | null;
}

/** What `plugin.devUsage` needs to know of a plugin's runs. */
export interface PluginRuns {
  /** When counting began. */
  since: string;
  /** When its process started; null while it does not run. */
  runningSince: string | null;
}

/** What plugins wrote and did, for the developer's log and usage pages. */
export class MockPluginActivity {
  private readonly logs = new Map<string, PluginLog>();
  private readonly counts = new Map<string, UsageCount>();

  constructor(private readonly runtime: MockRuntime) {}

  /** `plugin.devLogs`; a `chatty` plugin wrote so much that only its newest lines are kept. */
  logsOf(plugin: InstalledPlugin, after: number | undefined, chatty: boolean): DevLogs {
    const log = this.logOf(plugin, chatty);
    this.catchUp(log, plugin);
    return answerOf(log, after);
  }

  /** A line the app adds to a plugin's log, once anyone looked at the log. */
  write(plugin: string, level: PluginLogLevel, message: string): void {
    const log = this.logs.get(plugin);
    if (log) append(log, this.runtime.now(), level, message);
  }

  /** Drops the log and usage of a plugin removed with its data. */
  forget(plugin: string): void {
    this.logs.delete(plugin);
    this.counts.delete(plugin);
  }

  /** `plugin.devUsage`: the counts grow and the readings move at each look while it runs. */
  usageOf(plugin: InstalledPlugin, runs: PluginRuns): PluginUsage {
    const now = this.runtime.now();
    const count = this.countOf(plugin.id, runs.since, now);
    const look = count.looks;
    const isRunning = runs.runningSince !== null;
    if (isRunning) {
      count.looks += 1;
      count.ranAt = now;
    }
    const cpu = CPU[look % CPU.length] ?? 1.6;
    const memory = 41 * MEBIBYTE + (MEMORY[look % MEMORY.length] ?? 0) * 65_536;
    const { restartAt } = count;
    return {
      plugin: plugin.id,
      since: runs.since,
      methods: METHODS.map(({ method, calls, grows, denied, rateLimited }) => ({
        method,
        calls: calls + grows * look,
        denied: denied.map((denial) => ({ ...denial })),
        rateLimited,
      })),
      resources: {
        cpuPercent: isRunning ? cpu : null,
        memoryBytes: isRunning ? memory : null,
        memoryLimitBytes: plugin.tier === 'official' ? null : MEMORY_LIMIT,
        busyLimitMs: BUSY_LIMIT_MS,
        runningSince: runs.runningSince,
        restarts: restartAt ? 1 : 0,
        lastRestart: restartAt ? { at: restartAt, reason: RESTART_REASON } : null,
        timeouts: restartAt ? 2 : 0,
      },
      events: eventsBefore(count.ranAt, look),
    };
  }

  private countOf(plugin: string, since: string, now: number): UsageCount {
    const known = this.counts.get(plugin);
    if (known) return known;
    const restartAt = now - RESTARTED_AGO;
    const count: UsageCount = {
      looks: 0,
      ranAt: now,
      restartAt: Date.parse(since) < restartAt ? new Date(restartAt).toISOString() : null,
    };
    this.counts.set(plugin, count);
    return count;
  }

  /** The lines a plugin wrote before anyone looked, from its start or the last 20 minutes. */
  private logOf(plugin: InstalledPlugin, chatty: boolean): PluginLog {
    const known = this.logs.get(plugin.id);
    if (known) return known;
    const now = this.runtime.now();
    const count = chatty ? SEEDED_CHATTY : SEEDED;
    const longest = chatty ? 25 * MINUTE : 20 * MINUTE;
    const span = Math.min(Math.max(now - Date.parse(plugin.updatedAt), 10 * SECOND), longest);
    const host = hostOf(plugin);
    const log: PluginLog = { lines: [], next: 1, writtenTo: now };
    for (let index = 0; index < count; index += 1) {
      const [level, message] = seededLine(plugin, host, index, count);
      append(log, now - span + (span * index) / count, level, message);
    }
    this.logs.set(plugin.id, log);
    return log;
  }

  /** In the live preview, a running plugin goes on writing while nobody looks. */
  private catchUp(log: PluginLog, plugin: InstalledPlugin): void {
    const now = this.runtime.now();
    if (!this.runtime.options.live || plugin.state !== 'running') {
      log.writtenTo = now;
      return;
    }
    const due = Math.floor((now - log.writtenTo) / WRITE_EVERY);
    if (due < 1) return;
    log.writtenTo += due * WRITE_EVERY;
    const host = hostOf(plugin);
    for (let left = Math.min(due, MOST_AT_ONCE) - 1; left >= 0; left -= 1) {
      const [level, message] = lineAt(log.next, host);
      append(log, log.writtenTo - left * WRITE_EVERY, level, message);
    }
  }
}

function append(log: PluginLog, at: number, level: PluginLogLevel, message: string): void {
  log.lines.push({ seq: log.next, at: new Date(at).toISOString(), level, message });
  log.next += 1;
  if (log.lines.length > KEPT) log.lines.splice(0, log.lines.length - KEPT);
}

/** Lines after `after`, or the newest without it; `skipped` when some between were dropped. */
function answerOf(log: PluginLog, after: number | undefined): DevLogs {
  const from = after ?? 0;
  const lines = log.lines.filter((line) => line.seq > from).slice(-MOST_ANSWERED);
  const first = lines[0];
  return {
    lines: structuredClone(lines),
    last: log.lines.at(-1)?.seq ?? 0,
    skipped: after !== undefined && first !== undefined && first.seq > after + 1,
  };
}

function hostOf(plugin: InstalledPlugin): string {
  return plugin.abilities.connects[0]?.host ?? 'api.example.com';
}

function seededLine(
  plugin: InstalledPlugin,
  host: string,
  index: number,
  count: number,
): [PluginLogLevel, string] {
  if (index === 0) return ['info', `started ${plugin.slug} ${plugin.version}`];
  if (index === count - 18) return ['info', MARKUP_LINE];
  if (index === count - 9) return ['debug', LONG_LINE];
  return lineAt(index, host);
}

/** What a plugin writes as it goes, line after line. */
function lineAt(index: number, host: string): [PluginLogLevel, string] {
  const millis = 90 + ((index * 37) % 240);
  switch (index % 12) {
    case 0:
      return ['debug', `account.usage: Work at ${40 + ((index * 3) % 45)}%`];
    case 1:
      return ['info', `refreshed in ${millis} ms`];
    case 2:
      return ['debug', `http.fetch GET https://${host}/v1/status -> 200 in ${millis} ms`];
    case 3:
      return ['debug', 'ui message from main: {"type":"refresh"}'];
    case 4:
      return ['info', 'read 4 accounts'];
    case 5:
      return ['debug', `cache hit (age ${index % 60} s)`];
    case 6:
      return ['warn', 'usage for Research is below 15%'];
    case 7:
      return ['debug', 'subscribed to accounts.changed'];
    case 8:
      return ['info', 'page main opened'];
    case 9:
      return ['warn', 'http.fetch denied: example.org is not listed in cm-plugin.json'];
    case 10:
      return ['error', `request to ${host} failed: connection reset by peer; retrying in 5 s`];
    default:
      return ['debug', `tick ${index}`];
  }
}

/** The events a plugin got before `time`, newest first, a few seconds apart. */
function eventsBefore(time: number, look: number): PluginEventSeen[] {
  const events: PluginEventSeen[] = [];
  let at = time - 2 * SECOND;
  for (let index = 0; index < EVENTS; index += 1) {
    const kind = EVENT_KINDS[(index + look) % EVENT_KINDS.length] ?? 'account.usage';
    events.push({ kind, at: new Date(at).toISOString() });
    at -= (3 + ((index * 7) % 5)) * SECOND;
  }
  return events;
}
