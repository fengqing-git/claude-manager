// A conversation a paired phone started, as the background service runs it on its own engine: a
// host it made for the phone (`{"madeFor": "phone"}`) with no tab of the app, and the live entry
// `chat.list` gives it. `?phoneChat=working` previews one in the Work account while Claude
// replies, `?phoneChat=terminal` one that waits in the computer's terminal, `?phoneChat=expired`
// one whose question nobody answered in time and moved to that terminal; tests ask with the
// `phoneChat` option. Its entry joins the tabs' in `chat.list`; nothing else of it is played.
import { DaemonError } from '../errors';
import type { MethodName } from '../methods';
import type { ChatHost, ChatListEntry, ChatListPage, ChatRecord } from '../types';
import { HOME, ids } from './fixtures';
import type { MockRuntime } from './runtime';
import { mockSessionId } from './scripts/chatHistory';

export type MockPhoneChat = 'off' | 'working' | 'terminal' | 'expired';

const SCENARIOS: readonly MockPhoneChat[] = ['off', 'working', 'terminal', 'expired'];
const HOST_ID = '0192f7a0-00c4-7000-8000-00000000f001';

type AnyHandler = (params: unknown) => unknown;

export function phoneChatFromUrl(): MockPhoneChat {
  if (typeof window === 'undefined') return 'off';
  const value = new URLSearchParams(window.location.search).get('phoneChat');
  return SCENARIOS.find((scenario) => scenario === value) ?? 'off';
}

export class MockPhoneChats {
  private host: ChatHost | null;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly scenario: MockPhoneChat,
    private readonly appVersion: () => string,
  ) {
    this.host =
      scenario === 'off'
        ? null
        : {
            id: HOST_ID,
            instance: ids.work,
            cwd: `${HOME}/Developer/app`,
            record: { madeFor: 'phone' },
            revision: 1,
            appVersion: '',
            state: { kind: 'live' },
            terminal: {
              state: { kind: 'running' },
              first: 0,
              next: 0,
              size: { cols: 100, rows: 30 },
              hasViewer: false,
            },
            bridge: { state: { kind: 'running' }, first: 1, next: 1, size: null, hasViewer: false },
            engine: 'daemon',
            chat: { instance: ids.work, session: mockSessionId(1) },
          };
  }

  private waiting(): Pick<ChatListEntry, 'state' | 'need'> {
    switch (this.scenario) {
      case 'terminal':
        return { state: 'needsApproval', need: { kind: 'terminal', reason: 'permission' } };
      case 'expired':
        return {
          state: 'needsAnswer',
          need: { kind: 'terminal', reason: 'question', isExpired: true },
        };
      default:
        return { state: 'replying' };
    }
  }

  private entry(): ChatListEntry | null {
    if (!this.host?.chat) return null;
    return {
      chat: this.host.chat,
      title: '修正登入後 token 過期被登出的問題',
      project: this.host.cwd,
      updatedAt: new Date().toISOString(),
      ...this.waiting(),
      isUnseen: false,
      isLinuxOnly: false,
      isHeadless: false,
    };
  }

  private view(host: ChatHost): ChatHost {
    return structuredClone({ ...host, appVersion: this.appVersion() });
  }

  private isOurs(id: unknown): boolean {
    return this.host !== null && id === this.host.id;
  }

  /** `base`'s handlers, with the phone's host and its live entry put in. */
  handlers(base: Partial<Record<MethodName, AnyHandler>>): Partial<Record<MethodName, AnyHandler>> {
    const call = (method: MethodName, params: unknown) => {
      const handler = base[method];
      if (!handler) throw new DaemonError({ code: 'invalid_request', message: method });
      return handler(params);
    };
    return {
      'chatHost.list': (params) => {
        const listed = call('chatHost.list', params) as ChatHost[];
        const { instance } = (params ?? {}) as { instance?: string };
        const isShown = this.host && (instance === undefined || instance === this.host.instance);
        return isShown && this.host ? [...listed, this.view(this.host)] : listed;
      },
      'chatHost.update': (params) => {
        const { host, record, revision } = params as {
          host: string;
          record: ChatRecord;
          revision: number;
        };
        if (!this.isOurs(host) || !this.host) return call('chatHost.update', params);
        if (revision !== this.host.revision) {
          return this.runtime.fail('conflict', 'the record changed meanwhile', {
            revision: String(this.host.revision),
          });
        }
        this.host = { ...this.host, record: structuredClone(record), revision: revision + 1 };
        this.runtime.emit({ event: 'chatHost.changed', data: this.view(this.host) });
        return this.view(this.host);
      },
      'chatHost.end': (params) => {
        const { host } = params as { host: string };
        if (!this.isOurs(host)) return call('chatHost.end', params);
        this.host = null;
        this.runtime.emit({ event: 'chatHost.removed', data: { id: host } });
        return null;
      },
      'chat.list': (params) => {
        const page = call('chat.list', params) as ChatListPage;
        const entry = this.entry();
        const { instance } = (params ?? {}) as { instance?: string };
        const isShown = entry && (instance === undefined || instance === entry.chat.instance);
        return isShown ? { ...page, live: [...page.live, entry] } : page;
      },
      // Its `claude` runs in the account's Linux, which says so as of any other.
      'conversations.inUse': (params) => {
        const { session } = params as { session: string };
        if (!this.host?.chat || session !== this.host.chat.session) {
          return call('conversations.inUse', params);
        }
        return [{ instance: this.host.instance, busy: this.scenario === 'working' }];
      },
    };
  }
}
