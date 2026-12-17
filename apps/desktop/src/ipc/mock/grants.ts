import { resolveLanguage } from '@/i18n';
import type { Methods } from '../methods';
import type {
  Language,
  PluginGrant,
  PluginGrantEnd,
  PluginGrantRecord,
  PluginGrantRefusal,
} from '../types';
import { SAMPLE_PEER, sampleGrantPlugin, sampleGrantRecords } from './grantSamples';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (params: Methods[M]['params']) => Methods[M]['result'];

const SECOND = 1_000;
const MINUTE = 60 * SECOND;
/** As the daemon counts: 90 seconds to answer, 30 minutes to connect, 8 hours at most. */
const ANSWER = 90 * SECOND;
const CONNECT = 30 * MINUTE;
const LONGEST = 480 * MINUTE;
const DEFAULT_LOG = 50;
/** In the preview the other side connects this long after the person allows it. */
const CONNECTS_AFTER = 2_500;
/** The sample session under way: what it took to allow and connect, and how long it has lasted. */
const SAMPLE = { answered: 8 * SECOND, connected: 21 * SECOND, lasted: 12 * MINUTE + 34 * SECOND };

/**
 * Where a plugin's session on this computer stands in the mock; `?grants=<name>` picks one for
 * the browser preview, `scenarios.grants` at any time. `away`: the other side lost its
 * connection. `log`: none now, only those of before.
 */
export const MOCK_GRANT_SCENARIOS = ['none', 'asking', 'waiting', 'active', 'away', 'log'] as const;

export type MockGrantScenario = (typeof MOCK_GRANT_SCENARIOS)[number];

/** What happens next to a session, apart from ending. */
export type MockGrantStep = 'ask' | 'connect' | 'disconnect';

export function grantsFromUrl(): MockGrantScenario {
  if (typeof window === 'undefined') return 'none';
  const value = new URLSearchParams(window.location.search).get('grants');
  return MOCK_GRANT_SCENARIOS.find((scenario) => scenario === value) ?? 'none';
}

function at(milliseconds: number): string {
  return new Date(milliseconds).toISOString();
}

/** The daemon's grants: one at a time, each answered at this computer, all of them recorded. */
export class MockGrants {
  private current: PluginGrant | null = null;
  private connections = 0;
  private refused: PluginGrantRefusal[] = [];
  private records: PluginGrantRecord[] = [];
  private count = 0;
  private timer: (() => void) | null = null;

  constructor(
    private readonly runtime: MockRuntime,
    initial: MockGrantScenario,
  ) {
    runtime.subscribe((event) => {
      if (event.event === 'auth.changed' && event.data.state === 'signedOut') this.end('signedOut');
    });
    this.scenario(initial);
  }

  // ── Development and tests ──

  scenario(name: MockGrantScenario): void {
    this.settle(null);
    const now = this.runtime.now();
    this.records = name === 'none' ? [] : sampleGrantRecords(now, this.language());
    if (name === 'none' || name === 'log') {
      this.changed();
    } else if (name === 'asking') {
      this.ask();
    } else if (name === 'waiting') {
      this.ask();
      this.allow();
    } else {
      const started = now - SAMPLE.lasted;
      const allowed = started - SAMPLE.connected;
      this.ask(SAMPLE_PEER, allowed - SAMPLE.answered);
      this.allow(allowed);
      this.connect(started);
      this.refused = [{ method: 'instance.delete', count: 2 }];
      if (name === 'away') this.disconnect();
    }
  }

  step(step: MockGrantStep): void {
    if (step === 'ask') this.ask();
    else if (step === 'connect') this.connect();
    else this.disconnect();
  }

  /** The plugin asks to let someone in; only one at a time may. */
  ask(
    peer: { peerLabel: string; peerDetail?: string } = SAMPLE_PEER,
    now = this.runtime.now(),
  ): PluginGrant | null {
    if (this.current) return null;
    this.count += 1;
    this.connections = 0;
    this.refused = [];
    this.current = {
      id: `grant-${this.count}`,
      ...sampleGrantPlugin(this.language()),
      ...peer,
      state: 'asking',
      connected: false,
      requestedAt: at(now),
      until: at(now + ANSWER),
    };
    this.later(ANSWER, () => this.end('unanswered'));
    this.changed();
    return { ...this.current };
  }

  /** The other side connects, for the first time or again. */
  connect(now = this.runtime.now()): void {
    const { current } = this;
    if (!current?.allowedAt) return;
    this.connections += 1;
    this.settle({
      ...current,
      state: 'active',
      connected: true,
      startedAt: current.startedAt ?? at(now),
      until: at(Date.parse(current.allowedAt) + LONGEST),
    });
    this.changed();
  }

  /** The other side loses its connection; the session goes on. */
  disconnect(): void {
    if (this.current?.state !== 'active') return;
    this.settle({ ...this.current, connected: false });
    this.changed();
  }

  end(reason: PluginGrantEnd): void {
    const { current } = this;
    if (!current) return;
    const ended = { ...this.recordOf(current), endedAt: this.runtime.timestamp(), reason };
    this.records = [ended, ...this.records];
    this.settle(null);
    this.changed(ended);
  }

  // ── The daemon's side ──

  private language(): Language {
    const system = typeof navigator === 'undefined' ? [] : navigator.languages;
    return resolveLanguage(this.runtime.state.preferences.language, system);
  }

  private settle(next: PluginGrant | null): void {
    this.timer?.();
    this.timer = null;
    this.current = next;
  }

  /** Nothing happens by itself in tests; they say what does. */
  private later(milliseconds: number, task: () => void): void {
    if (this.runtime.options.live) this.timer = this.runtime.schedule(milliseconds, task);
  }

  private allow(now = this.runtime.now()): void {
    if (this.current?.state !== 'asking') return;
    this.settle({
      ...this.current,
      state: 'waiting',
      allowedAt: at(now),
      until: at(now + CONNECT),
    });
    this.later(CONNECTS_AFTER, () => this.connect());
    this.changed();
  }

  private recordOf(grant: PluginGrant): PluginGrantRecord {
    const { state: _state, connected: _connected, until: _until, peerDetail: _, ...kept } = grant;
    return { ...kept, connections: this.connections, refused: this.refused };
  }

  private grants(): PluginGrant[] {
    return this.current ? [{ ...this.current }] : [];
  }

  private changed(ended?: PluginGrantRecord): void {
    const data = { grants: this.grants(), ...(ended ? { ended } : {}) };
    this.runtime.emit({ event: 'plugin.grantsChanged', data });
  }

  // ── Methods ──

  private answer: Handler<'plugin.grantAnswer'> = ({ grant, allow }) => {
    if (this.current?.id !== grant) {
      this.runtime.fail('not_found', 'this session is over', { what: 'grant' });
    }
    if (allow) this.allow();
    else this.end(this.current?.state === 'asking' ? 'refused' : 'byPerson');
    return null;
  };

  private endIt: Handler<'plugin.grantEnd'> = ({ grant }) => {
    if (this.current?.id === grant) this.end('byPerson');
    return null;
  };

  private log: Handler<'plugin.grantLog'> = ({ limit = DEFAULT_LOG }) =>
    [...(this.current ? [this.recordOf(this.current)] : []), ...this.records].slice(0, limit);

  handlers() {
    return {
      'plugin.grants': () => ({ grants: this.grants() }),
      'plugin.grantAnswer': this.answer,
      'plugin.grantEnd': this.endIt,
      'plugin.grantLog': this.log,
    } satisfies { [M in keyof Methods]?: Handler<M> };
  }
}
