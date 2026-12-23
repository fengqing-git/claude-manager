// `?toolRuns`: conversations full of repeated calls, to look at the lines they share
// (`features/claudeChat/runs`). An ordinary one is open in Work, and 「登入頁改版」's 駕駛員 and one
// of its members have one each; all three end in a build that is still followed, and it goes on by
// itself unless the address holds it (`&hold`).
import type { ChatCommand, ChatStatus } from '@/gen/proto';
import type {
  ChatWatch,
  ChatWatchHandlers,
  HeldTerminalSession,
  TerminalHandlers,
} from '../../client';
import { DaemonError } from '../../errors';
import type { MethodName } from '../../methods';
import type { ChatHost, ChatRecord, WatchChatParams } from '../../types';
import { ChatLog, IDLE, type LoggedChat, loggedChat } from '../chats/chatLog';
import { streamReply } from '../chats/chatReply';
import { openWatch } from '../chats/chatWatch';
import { readyFrame } from '../chats/desktopFrame';
import { MOCK_MODELS, modelControls } from '../claudeModels';
import { LeadTerminal } from '../crew/leadTerminals';
import { LEAD_SESSION, taskSession } from '../crew/samples';
import { HOME, ids } from '../fixtures';
import type { MockRuntime } from '../runtime';
import { jobLook, queueLook } from './buildLog';
import { CHAT_JOB, CHAT_LOOKS, CHAT_LOOKS_IN_ALL, chatLines } from './chatLines';
import {
  LEAD_JOB,
  LEAD_LOOKS,
  LEAD_LOOKS_IN_ALL,
  leadLines,
  MEMBER_JOB,
  MEMBER_LOOKS,
  MEMBER_LOOKS_IN_ALL,
  memberLines,
} from './crewLines';
import { type Called, itemsOf, type Line, toolBody } from './lines';

const HOST_ID = '0192f7a0-00c4-7000-8000-00000000f201';
const SESSION = '0192f7a0-0006-7000-8001-000000000f02';
const FOLDER = `${HOME}/Developer/app`;
const TITLE = '报表时间早了八小时';
const SECOND = 1000;
/** Between two looks at the build: Claude reads one and asks for the next. */
const PAUSE_MS = 900;
/** Every so many looks at the build, one at the queue. */
const QUEUE_EVERY = 8;

const TO_THE_PERSON = '这是一段样本，不会真的执行。';

type AnyHandler = (params: unknown) => unknown;

interface Sample {
  chat: LoggedChat;
  job: string;
  looks: number;
  looksInAll: number;
  done: string;
  isPlaying: boolean;
}

function param(name: string): string | null {
  if (!import.meta.env.DEV || typeof window === 'undefined') return null;
  return new URLSearchParams(window.location.search).get(name);
}

const flag = (name: string) => param(name) !== null;

/** `&long=50`: the ordinary conversation that many times over, to see how a long one does. */
function repeated(lines: readonly Line[]): Line[] {
  const times = Math.min(200, Math.max(1, Number(param('long')) || 1));
  return Array.from({ length: times }, () => lines).flat();
}

function sampleOf(
  lines: readonly Line[],
  now: number,
  name: string,
  follows: Omit<Sample, 'chat' | 'isPlaying'>,
): Sample {
  const items = itemsOf(lines, now, `run-${name}`);
  const status: ChatStatus = {
    state: 'replying',
    isLive: true,
    turnTokens: 9400,
    turnStartedAt: items[0]?.at ?? new Date(now).toISOString(),
  };
  return {
    chat: { ...loggedChat(`mock-run-${name}`, items), status },
    ...follows,
    isPlaying: false,
  };
}

export class MockToolRuns {
  private readonly samples = new Map<string, Sample>();
  private readonly log: ChatLog;
  private host: ChatHost | null = null;
  private terminal: LeadTerminal | null = null;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly appVersion: () => string,
  ) {
    this.log = new ChatLog(runtime, 'run-new');
    if (!flag('toolRuns')) return;
    // The card over 協作's conversation starts folded: the conversation is what is looked at.
    window.localStorage.setItem('cm:crew-flow-folded', '1');
    const now = runtime.now();
    this.samples.set(
      SESSION,
      sampleOf(repeated(chatLines(FOLDER)), now, 'chat', {
        job: CHAT_JOB,
        looks: CHAT_LOOKS,
        looksInAll: CHAT_LOOKS_IN_ALL,
        done: '编好了，安装包里导出的时间也对。这件事做完了。',
      }),
    );
    this.samples.set(
      `${LEAD_SESSION}1`,
      sampleOf(leadLines(), now, 'lead', {
        job: LEAD_JOB,
        looks: LEAD_LOOKS,
        looksInAll: LEAD_LOOKS_IN_ALL,
        done: '编好了，你可以试新的登录页。剩下两件做完，我合进来再告诉你。',
      }),
    );
    this.samples.set(
      taskSession(2),
      sampleOf(memberLines(FOLDER), now, 'member', {
        job: MEMBER_JOB,
        looks: MEMBER_LOOKS,
        looksInAll: MEMBER_LOOKS_IN_ALL,
        done: '编好了，打包后的样式和预览一样。我现在交件。',
      }),
    );
    this.host = {
      id: HOST_ID,
      instance: ids.work,
      cwd: FOLDER,
      record: {
        v: 1,
        tab: { id: 'tool-runs', order: 0, isActive: true, title: TITLE, resume: SESSION },
      } as unknown as ChatRecord,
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
      chat: { instance: ids.work, session: SESSION },
    };
  }

  private view(host: ChatHost): ChatHost {
    return structuredClone({ ...host, appVersion: this.appVersion() });
  }

  attachTerminal(host: string, handlers: TerminalHandlers): HeldTerminalSession | null {
    if (host !== this.host?.id) return null;
    this.terminal ??= new LeadTerminal(this.runtime, 'Work');
    return this.terminal.attach(handlers);
  }

  watch(params: WatchChatParams, handlers: ChatWatchHandlers): ChatWatch | null {
    const sample = this.samples.get(params.chat.session.toLowerCase());
    if (!sample) return null;
    if (!sample.isPlaying) this.play(sample);
    return openWatch(this.runtime, sample.chat, this.log, params, handlers, {
      viewer: `main:${params.place}`,
      chat: () => params.chat,
      title: () => (params.chat.session === SESSION ? TITLE : ''),
      cwd: () => FOLDER,
      controls: () => ({
        mode: 'default',
        modes: ['default', 'acceptEdits', 'plan'],
        ...modelControls(MOCK_MODELS, 'opus'),
        effort: 'high',
      }),
      earlier: () => undefined,
      desktop: (chat) => ({ ...readyFrame(chat), sessionCwd: FOLDER }),
    });
  }

  /** The build goes on: look after look, until it is done and Claude says so. */
  private play(sample: Sample): void {
    sample.isPlaying = true;
    this.runtime.schedule(1200, () => this.look(sample, sample.looks));
  }

  private look(sample: Sample, at: number): void {
    const { chat } = sample;
    if (chat.status.state !== 'replying') return;
    if (at >= sample.looksInAll) {
      this.reply(sample, sample.done);
      return;
    }
    const isQueue = at > sample.looks && at % QUEUE_EVERY === 0;
    const next = () => this.follow(sample, jobLook(sample.job, at, sample.looksInAll), at + 1);
    if (isQueue) this.call(chat, queueLook, next);
    else next();
  }

  private follow(sample: Sample, called: Called, next: number): void {
    this.call(sample.chat, called, () =>
      this.runtime.schedule(PAUSE_MS, () => this.look(sample, next)),
    );
  }

  private call(chat: LoggedChat, called: Called, then: () => void): void {
    const item = this.log.add(chat, toolBody(called, 'running'));
    if (flag('hold')) return;
    this.runtime.schedule((called.seconds ?? 1) * SECOND, () => {
      const { body } = item;
      if (body.kind !== 'tool') return;
      const endedAt = this.runtime.timestamp();
      this.log.change(chat, {
        ...item,
        body: { ...body, state: 'done', output: called.output, endedAt },
      });
      then();
    });
  }

  private reply({ chat }: Sample, text: string): void {
    streamReply(this.runtime, this.log, chat, text, {
      isGoing: () => chat.status.state === 'replying',
      onDone: () => {},
    });
  }

  private command(sample: Sample, { action }: ChatCommand) {
    const { chat } = sample;
    switch (action.kind) {
      case 'send':
        this.log.setStatus(chat, IDLE);
        this.log.add(chat, { kind: 'user', text: action.text, images: [], fromQueue: false });
        this.log.setStatus(chat, {
          state: 'replying',
          isLive: true,
          turnTokens: 0,
          turnStartedAt: this.runtime.timestamp(),
        });
        this.reply(sample, TO_THE_PERSON);
        return { outcome: 'done' };
      case 'stop':
        this.log.setStatus(chat, IDLE);
        return { outcome: 'done' };
      default:
        return this.runtime.fail('invalid_request', 'not in this sample', {
          reason: 'unsupported',
        });
    }
  }

  /** `base`'s handlers, with the samples put in; `base` itself without `?toolRuns`. */
  handlers(base: Partial<Record<MethodName, AnyHandler>>): Partial<Record<MethodName, AnyHandler>> {
    if (this.samples.size === 0) return {};
    const call = (method: MethodName, params: unknown) => {
      const handler = base[method];
      if (!handler) throw new DaemonError({ code: 'invalid_request', message: method });
      return handler(params);
    };
    const own = (params: unknown) => {
      const { chat } = (params ?? {}) as { chat?: { session?: string } };
      return this.samples.get(chat?.session?.toLowerCase() ?? '');
    };
    return {
      'chatHost.list': (params) => {
        const listed = call('chatHost.list', params) as ChatHost[];
        const { instance } = (params ?? {}) as { instance?: string };
        const isShown = this.host && (instance === undefined || instance === this.host.instance);
        return isShown && this.host ? [...listed, this.view(this.host)] : listed;
      },
      'chatHost.update': (params) => {
        const { host, record } = params as { host: string; record: ChatRecord };
        if (host !== this.host?.id || !this.host) return call('chatHost.update', params);
        this.host = {
          ...this.host,
          record: structuredClone(record),
          revision: this.host.revision + 1,
        };
        this.runtime.emit({ event: 'chatHost.changed', data: this.view(this.host) });
        return this.view(this.host);
      },
      'chatHost.end': (params) => {
        const { host } = params as { host: string };
        if (host !== this.host?.id) return call('chatHost.end', params);
        this.host = null;
        this.runtime.emit({ event: 'chatHost.removed', data: { id: host } });
        return null;
      },
      'chat.command': (params) => {
        const sample = own(params);
        return sample ? this.command(sample, params as ChatCommand) : call('chat.command', params);
      },
      'chat.seen': (params) => (own(params) ? null : call('chat.seen', params)),
      'chat.items': (params) => (own(params) ? { items: [] } : call('chat.items', params)),
      'conversations.inUse': (params) => {
        const { session } = params as { session: string };
        if (!this.host || session !== SESSION) return call('conversations.inUse', params);
        return [{ instance: this.host.instance, busy: true }];
      },
    };
  }
}
