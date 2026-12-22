import type { NoticePlace } from '@/ipc/client';
import type { MethodName, ParamsOf, ResultOf } from '@/ipc/methods';
import type { DeskNotice, DeskNoticeEnd } from '@/ipc/types';
import type { Box, NoticeLook, NoticeShell, ShellMessage } from '../shell/shell';

type Answer = (params: unknown) => unknown;

/** The shell without the app: what the page tells it is kept, what it tells the page is given. */
export class FakeShell implements NoticeShell {
  readonly boxes: (readonly Box[])[] = [];
  readonly keyboards: boolean[] = [];
  readonly opened: NoticePlace[] = [];
  readonly calls: { method: MethodName; params: unknown }[] = [];
  notices: DeskNotice[];
  look: NoticeLook;
  isShown = true;
  isConnected = true;
  isOperated = false;
  more = 0;
  private revision = 0;
  /** What is said is taken, and that is all; the other methods answer with nothing until told. */
  private readonly answers = new Map<MethodName, Answer>([
    ['chat.command', () => ({ outcome: 'done' })],
    ['crew.boardPost', () => ({ state: 'answered' })],
  ]);
  private listener: ((message: ShellMessage) => void) | null = null;

  constructor(notices: DeskNotice[] = [], look: NoticeLook = { language: 'zh-TW', theme: null }) {
    this.notices = notices;
    this.look = look;
  }

  start(listener: (message: ShellMessage) => void): () => void {
    this.listener = listener;
    this.sayState();
    return () => {
      if (this.listener === listener) this.listener = null;
    };
  }

  layout(cards: readonly Box[]): void {
    this.boxes.push(cards);
  }

  keyboard(wanted: boolean): void {
    this.keyboards.push(wanted);
    this.say({ kind: 'keyboard', hasIt: wanted });
  }

  open(place: NoticePlace): Promise<void> {
    this.opened.push(place);
    return Promise.resolve();
  }

  async call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>> {
    this.calls.push({ method, params });
    const answer = this.answers.get(method);
    return (await answer?.(params)) as ResultOf<M>;
  }

  /** What `method` answers from now on: a value, or an error to throw. */
  answer(method: MethodName, answer: Answer): void {
    this.answers.set(method, answer);
  }

  callsOf(method: MethodName): unknown[] {
    return this.calls.filter((call) => call.method === method).map(({ params }) => params);
  }

  say(message: ShellMessage): void {
    this.listener?.(message);
  }

  sayState(): void {
    this.say({
      kind: 'state',
      look: this.look,
      connected: this.isConnected,
      isOperated: this.isOperated,
      isShown: this.isShown,
      notices: this.list(),
    });
  }

  /** The daemon's list changes; `left` says of those that went why. */
  give(notices: DeskNotice[], left: { id: string; why: DeskNoticeEnd }[] = []): void {
    this.notices = notices;
    this.say({ kind: 'notices', notices: { ...this.list(), left } });
  }

  /** Nobody is signed in to the app any more. */
  signOut(): void {
    this.notices = [];
    this.say({ kind: 'notices', notices: { ...this.list(), isSignedOut: true } });
  }

  private list() {
    this.revision += 1;
    const { notices, more, revision } = this;
    return { epoch: 'run-1', revision, notices, more };
  }
}
