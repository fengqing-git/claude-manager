// The account's session a chat tab's `claude` counts as while its conversation runs, so the
// account's sessions include it, and so it ends with the account when that stops.
import type { SessionInfo } from '../../types';
import type { MockRuntime } from '../runtime';
import type { TabChat } from './tabChat';

export type SessionEndListener = (session: SessionInfo) => void;

export class TabSessions {
  private readonly open = new Map<string, TabChat>();

  constructor(
    private readonly runtime: MockRuntime,
    onSessionEnd: (listener: SessionEndListener) => void,
  ) {
    onSessionEnd((session) => {
      const tab = this.open.get(session.id);
      if (!tab) return;
      this.open.delete(session.id);
      tab.claude?.endWithAccount(session.instance);
    });
  }

  /** Its `claude` started: the account has one more session. */
  started(tab: TabChat): void {
    const session: SessionInfo = {
      id: crypto.randomUUID(),
      instance: tab.chat.instance,
      kind: 'claude',
      client: 'gui',
      cwd: tab.folder,
      origin: 'Claude Manager',
      startedAt: this.runtime.timestamp(),
    };
    this.open.set(session.id, tab);
    this.runtime.state.sessions.push(session);
    this.runtime.emit({ event: 'session.opened', data: structuredClone(session) });
    this.counted(session.instance);
  }

  /** Its conversation is over: the session goes. */
  ended(tab: TabChat): void {
    const id = [...this.open].find(([, one]) => one === tab)?.[0];
    if (!id) return;
    this.open.delete(id);
    const { runtime } = this;
    runtime.state.sessions = runtime.state.sessions.filter((session) => session.id !== id);
    runtime.emit({ event: 'session.closed', data: { instance: tab.chat.instance, session: id } });
    this.counted(tab.chat.instance);
  }

  private counted(instance: string): void {
    const entry = this.runtime.state.instances.find((one) => one.instance.id === instance);
    if (entry) this.runtime.setStatus(entry, { sessions: this.runtime.sessionCount(instance) });
  }
}
