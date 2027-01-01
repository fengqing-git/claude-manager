// A command that goes on once its turn is over, of an agent the daemon is linked with, in the
// preview: a task of the desktop's panel, which writes more for a while, where that is told, and runs
// until it is stopped. It goes by the row that began it, as the subagents do (`codexAgents.ts`).
import { commandOutputOf } from '@/features/claudeChat/provider';
import type { DesktopTask } from '@/gen/proto';
import type { MockRuntime } from '../runtime';
import type { TabChat } from './tabChat';

const FIRST = '\n  VITE v7.3.0  ready in 412 ms\n\n  ➜  Local:   http://localhost:5173/\n';
const PAGES = ['/', '/src/main.ts', '/sign-in', '/assets/logo.svg'];
const WRITES_MS = 2000;
const MAX_LINES = 40;

export class CodexTasks {
  constructor(
    private readonly runtime: MockRuntime,
    /** The desktop's frame has something new to say. */
    private readonly changed: (tab: TabChat) => void,
  ) {}

  /** `command`, which `call` began, goes on by itself. */
  begin(tab: TabChat, call: string, command: string): void {
    const row = tab.items.find(({ body }) => body.kind === 'tool' && body.call === call);
    const id = row?.id ?? call;
    const isToldAtEnd = commandOutputOf(tab.provider) === 'atEnd';
    const task: DesktopTask = {
      id,
      kind: 'shell',
      title: command,
      detail: '',
      command,
      state: 'running',
      isBackground: true,
      startedAt: this.runtime.timestamp(),
      cliId: call,
      steps: [],
      stepCount: 0,
      summary: '',
      result: isToldAtEnd ? '' : FIRST,
      isHandedBack: false,
    };
    tab.tasks = [...tab.tasks, task];
    this.changed(tab);
    if (!isToldAtEnd) this.write(tab, id, 0);
  }

  /** All of them end where they are, and what the subagents among them sent out. */
  stopAll(tab: TabChat): void {
    const running = tab.tasks.filter(({ state }) => state === 'running');
    for (const { id } of running) {
      const task = runningTask(tab, id);
      if (task) endTask(tab, task, this.runtime.timestamp());
    }
    if (running.length > 0) this.changed(tab);
  }

  private write(tab: TabChat, id: string, count: number): void {
    if (count === MAX_LINES) return;
    this.runtime.schedule(WRITES_MS, () => {
      const task = tab.tasks.find((one) => one.id === id);
      if (tab.isOver || task?.state !== 'running') return;
      const line = `GET ${PAGES[count % PAGES.length]} 200 in ${8 + ((count * 7) % 23)} ms\n`;
      changeTask(tab, { ...task, result: task.result + line });
      this.changed(tab);
      this.write(tab, id, count + 1);
    });
  }
}

export function changeTask(tab: TabChat, task: DesktopTask): void {
  tab.tasks = tab.tasks.map((one) => (one.id === task.id ? task : one));
}

/** One that runs, for whoever wants it to end; null when there is none by that name. */
export function runningTask(tab: TabChat, id: string): DesktopTask | null {
  return tab.tasks.find((one) => one.id === id && one.state === 'running') ?? null;
}

/** Stops `task` where it is, and every subagent it sent out. */
export function endTask(tab: TabChat, task: DesktopTask, endedAt: string): void {
  const steps = task.steps.map((step) =>
    step.state === 'running' ? { ...step, state: 'stopped' as const, endedAt } : step,
  );
  changeTask(tab, { ...task, steps, state: 'stopped', endedAt });
  if (task.cliId === undefined) return;
  for (const one of tab.tasks) {
    if (one.parent === task.cliId && one.state === 'running') endTask(tab, one, endedAt);
  }
}
