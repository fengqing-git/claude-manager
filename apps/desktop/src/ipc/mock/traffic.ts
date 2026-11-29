import type { InstanceId, TrafficSample } from '../types';
import { ids, type MockInstance } from './fixtures';
import type { MockRuntime } from './runtime';

const KB = 1000;
const MB = 1000 * KB;

/** How an account tends to use the network: how often Claude streams, and how much. */
interface Habit {
  /** Chance each second that a burst of work starts. */
  burstChance: number;
  /** Typical download during a burst, in bytes a second. */
  burstDown: number;
}

const HABITS: Record<string, Habit> = {
  [ids.work]: { burstChance: 0.35, burstDown: 60 * KB },
  [ids.personal]: { burstChance: 0.12, burstDown: 18 * KB },
  [ids.clientA]: { burstChance: 0.22, burstDown: 32 * KB },
};
const USUAL: Habit = { burstChance: 0.18, burstDown: 24 * KB };

/** One run of an account: its totals, and the burst it is in. */
interface Flow {
  /** The status `since` of the run, so a restart begins new totals. */
  since: string;
  sent: number;
  received: number;
  burstLeft: number;
}

function between(low: number, high: number): number {
  return low + Math.random() * (high - low);
}

/** An idle account's keep-alives, well under a kilobyte a second. */
function keepAlive(): { up: number; down: number } {
  return { up: Math.round(between(40, 420)), down: Math.round(between(80, 760)) };
}

/**
 * Plausible `instance.traffic` for the mock: once a second for every running account, quiet
 * keep-alives with bursts while Claude works, a closing zero sample when the account stops.
 */
export class MockTraffic {
  private readonly flows = new Map<InstanceId, Flow>();
  private readonly heavy = new Set<InstanceId>();
  private readonly downloads = new Map<InstanceId, number>();

  constructor(private readonly runtime: MockRuntime) {}

  /** Samples every second from now on. */
  start(): void {
    const tick = () => {
      this.tick();
      this.runtime.schedule(1000, tick);
    };
    this.runtime.schedule(1000, tick);
  }

  /** Megabytes a second both ways, as while installing packages or uploading a project. */
  setHeavy(instance: InstanceId, isHeavy: boolean): void {
    if (isHeavy) this.heavy.add(instance);
    else this.heavy.delete(instance);
  }

  /**
   * What a setup step downloads, in bytes a second, so the samples match its progress; 0 keeps
   * the account quiet, `null` returns it to its usual habits.
   */
  setDownload(instance: InstanceId, bytesPerSecond: number | null): void {
    if (bytesPerSecond === null) this.downloads.delete(instance);
    else this.downloads.set(instance, bytesPerSecond);
  }

  /** One second of traffic for every account. */
  tick(): void {
    for (const entry of this.runtime.state.instances) {
      const id = entry.instance.id;
      const flow = this.flows.get(id);
      if (entry.status.state.kind !== 'running') {
        if (!flow) continue;
        this.flows.delete(id);
        this.emit({ instance: id, up: 0, down: 0, sent: flow.sent, received: flow.received });
        continue;
      }
      const current = flow?.since === entry.status.since ? flow : this.begin(entry);
      const { up, down } = this.rates(id, current);
      current.sent += up;
      current.received += down;
      this.emit({ instance: id, up, down, sent: current.sent, received: current.received });
    }
  }

  /** A run that began before the mock did has already moved some data. */
  private begin(entry: MockInstance): Flow {
    const seconds = Math.max(0, (this.runtime.now() - Date.parse(entry.status.since)) / 1000);
    const habit = HABITS[entry.instance.id] ?? USUAL;
    const average = habit.burstDown * habit.burstChance;
    const flow: Flow = {
      since: entry.status.since,
      sent: Math.round(seconds * average * 0.12),
      received: Math.round(seconds * average),
      burstLeft: 0,
    };
    this.flows.set(entry.instance.id, flow);
    return flow;
  }

  private rates(id: InstanceId, flow: Flow): { up: number; down: number } {
    if (this.heavy.has(id)) {
      return { up: Math.round(between(0.4, 1.8) * MB), down: Math.round(between(2.5, 11) * MB) };
    }
    const download = this.downloads.get(id);
    if (download !== undefined) {
      if (download < KB) return keepAlive();
      // Headers and resent packets add a little; the acknowledgements going out, a few percent.
      const down = Math.round(download * between(1, 1.03));
      return { up: Math.round(down * between(0.015, 0.03) + 400), down };
    }
    const habit = HABITS[id] ?? USUAL;
    if (flow.burstLeft === 0 && Math.random() < habit.burstChance) {
      flow.burstLeft = Math.round(between(2, 8));
    }
    if (flow.burstLeft === 0) return keepAlive();
    flow.burstLeft -= 1;
    const down = habit.burstDown * between(0.3, 2.4);
    return { up: Math.round(down * between(0.05, 0.18) + 600), down: Math.round(down) };
  }

  private emit(sample: TrafficSample): void {
    this.runtime.emit({ event: 'instance.traffic', data: sample });
  }
}
