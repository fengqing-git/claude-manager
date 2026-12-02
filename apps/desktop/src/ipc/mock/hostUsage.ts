// This computer's room for agents as `host.usage` answers in the browser preview: 16 GB with a
// little under half free and the processors drifting, the agent runs and the memory waits taken
// from the tasks. `?host=tight` previews a computer below its reserve, with tasks waiting.
import type { HostUsage } from '../types';
import { crewOf } from './crew';
import type { MockRuntime } from './runtime';

const GIB = 1024 ** 3;
const TOTAL = 16 * GIB;
/** A tenth of the total, 1–3 GiB, as the daemon keeps. */
const RESERVE = Math.min(3 * GIB, Math.max(GIB, TOTAL / 10));

function previewsTight(): boolean {
  return (
    typeof window !== 'undefined' &&
    new URLSearchParams(window.location.search).get('host') === 'tight'
  );
}

const between = (low: number, high: number) => low + Math.random() * (high - low);

export function hostUsageHandlers(runtime: MockRuntime) {
  const isTight = previewsTight();
  let cpu = 18;
  let available = isTight ? 1.3 * GIB : 6.4 * GIB;
  return {
    'host.usage': (): HostUsage => {
      cpu += (between(isTight ? 55 : 8, isTight ? 92 : 46) - cpu) * 0.35;
      const target = isTight ? between(1.05, 1.45) * GIB : between(5.6, 7.2) * GIB;
      available += (target - available) * 0.3;
      const tasks = crewOf(runtime).allTasks();
      const waiting = tasks.filter((task) => task.wait?.reason === 'memory').length;
      return {
        memoryTotal: TOTAL,
        memoryAvailable: Math.round(available),
        memoryReserve: Math.round(RESERVE),
        cpuPercent: Math.round(cpu * 10) / 10,
        agentsRunning: tasks.filter((task) => task.state === 'working' && 'agent' in task.worker)
          .length,
        tasksWaitingForMemory: isTight ? Math.max(2, waiting) : waiting,
        observedAt: new Date(runtime.now()).toISOString(),
      };
    },
  };
}
