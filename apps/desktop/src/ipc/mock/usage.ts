import type { Methods } from '../methods';
import type { InstanceId, InstanceUsage } from '../types';
import type { MockRuntime } from './runtime';

const MIB = 1024 * 1024;
const GIB = 1024 * MIB;

/** Where one account's meters are, drifting a little with every reading. */
interface Gauge {
  cores: number;
  memory: number;
  read: number;
  write: number;
  burstLeft: number;
  diskUsed: number;
  linuxAt: number;
}

function between(low: number, high: number): number {
  return low + Math.random() * (high - low);
}

/**
 * `?usage=full` previews an account near its limits: processors busy, memory and disk nearly
 * taken. Anything else gives the usual life of an account: mostly quiet, with bursts of work.
 */
function previewsFull(): boolean {
  return (
    typeof window !== 'undefined' &&
    new URLSearchParams(window.location.search).get('usage') === 'full'
  );
}

/** Plausible `instance.usage` for the mock: quiet most of the time, busy in bursts. */
export function usageHandlers(runtime: MockRuntime) {
  const gauges = new Map<InstanceId, Gauge>();
  const isFull = previewsFull();

  const reading = (id: InstanceId, cpus: number, limit: number, diskSize: number): Gauge => {
    const gauge = gauges.get(id) ?? {
      cores: 0.05,
      memory: limit * between(0.24, 0.32),
      read: 0,
      write: 0,
      burstLeft: 0,
      diskUsed: diskSize * between(0.09, 0.16),
      linuxAt: 0,
    };
    if (isFull) {
      gauge.cores = cpus * between(0.9, 0.98);
      gauge.memory = limit * between(0.93, 0.96);
      gauge.read = between(20, 60) * MIB;
      gauge.write = between(10, 30) * MIB;
      gauge.diskUsed = diskSize * 0.94;
    } else {
      if (gauge.burstLeft === 0 && Math.random() < 0.12)
        gauge.burstLeft = Math.ceil(between(3, 12));
      const isBusy = gauge.burstLeft > 0;
      gauge.burstLeft = Math.max(0, gauge.burstLeft - 1);
      const target = isBusy ? between(0.6, Math.min(cpus, 2.4)) : between(0.02, 0.09);
      gauge.cores += (target - gauge.cores) * 0.55;
      const memoryTarget = limit * (isBusy ? between(0.38, 0.5) : between(0.24, 0.3));
      gauge.memory += (memoryTarget - gauge.memory) * 0.12;
      gauge.read = isBusy ? between(0.4, 6) * MIB : Math.random() < 0.2 ? between(4, 80) * 1024 : 0;
      gauge.write = isBusy
        ? between(0.2, 3) * MIB
        : Math.random() < 0.3
          ? between(4, 40) * 1024
          : 0;
      gauge.diskUsed += gauge.write * 2 * 0.05;
    }
    gauges.set(id, gauge);
    return gauge;
  };

  const usage = ({ instance, linux }: Methods['instance.usage']['params']): InstanceUsage => {
    const entry = runtime.findInstance(instance);
    const { cpus, memoryMib, diskGib } = entry.instance.resources;
    const limit = memoryMib * MIB;
    const diskSize = diskGib * GIB;
    if (entry.status.state.kind !== 'running') {
      gauges.delete(entry.instance.id);
      return {
        cpuCores: null,
        cpus,
        memory: null,
        memoryLimit: limit,
        diskRead: null,
        diskWrite: null,
        diskUsed: null,
        diskSize,
        linux: null,
      };
    }
    const gauge = reading(entry.instance.id, cpus, limit, diskSize);
    const isLinuxFresh = linux && runtime.now() - gauge.linuxAt < 10_000;
    if (linux && !isLinuxFresh) gauge.linuxAt = runtime.now();
    const total = limit - 180 * MIB;
    return {
      cpuCores: gauge.cores,
      cpus,
      memory: Math.round(gauge.memory),
      memoryLimit: limit,
      diskRead: Math.round(gauge.read),
      diskWrite: Math.round(gauge.write),
      diskUsed: Math.round(gauge.diskUsed),
      diskSize,
      linux: linux
        ? {
            cpuBusy: Math.min(1, (gauge.cores / cpus) * 0.92),
            memoryTotal: total,
            memoryUsed: Math.round(Math.min(total, gauge.memory * 0.55)),
            memoryCached: Math.round(Math.min(total, gauge.memory * 0.32)),
          }
        : null,
    };
  };

  return { 'instance.usage': usage };
}
