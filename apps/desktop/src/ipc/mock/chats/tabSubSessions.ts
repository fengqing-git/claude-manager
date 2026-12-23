// The open sub-sessions of a chat tab's conversation in the preview, for 「子對話也用這個」 in its
// model menu: none until a message there names them (「子對話」 or "sub-sessions"), these four from
// then on. One is on a turn at first, and one has fast mode on, which not every model has.
import type {
  ChatControls,
  SubSessionModels,
  SubSessionSwitch,
  SubSessionSwitches,
} from '@/gen/proto';
import type { MockRuntime } from '../runtime';
import type { TabChat } from './tabChat';

const NAMED = /子對話|子对话|サブセッション|sub-?sessions?\b/i;
const TURN_MS = 30_000;
const SWITCH_MS = 900;

type Runs = Pick<ChatControls, 'model' | 'effort'>;

interface SubSession extends Runs {
  session: string;
  title: string;
  isFast: boolean;
  /** When the turn it is on ends. */
  freeAt: number;
  /** What it goes on with after that turn, once it was asked to. */
  next: Runs | null;
}

const isSame = (one: Runs, other: Runs) => one.model === other.model && one.effort === other.effort;

function samples(now: number): SubSession[] {
  const sample = (index: number, title: string, model: string, effort: string): SubSession => ({
    session: `0192f7a0-0009-7000-8000-00000000000${index}`,
    title,
    model,
    effort,
    isFast: false,
    freeAt: now,
    next: null,
  });
  return [
    sample(1, '補登入流程的測試', 'claude-sonnet-5-6', 'high'),
    { ...sample(2, '查 CI 變慢的原因', 'claude-sonnet-5-6', 'high'), freeAt: now + TURN_MS },
    sample(3, '整理 API 文件', 'claude-haiku-5-5', 'medium'),
    { ...sample(4, '比較兩種快取做法', 'claude-fable-5-2', 'xhigh'), isFast: true },
  ];
}

export class TabSubSessions {
  private readonly byTab = new WeakMap<TabChat, SubSession[]>();

  constructor(private readonly runtime: MockRuntime) {}

  models(tab: TabChat): SubSessionModels {
    const open = this.of(tab);
    const others = open.filter((one) => !isSame(one.next ?? one, tab.controls));
    return { open: open.length, others: others.length };
  }

  async switchAll(tab: TabChat): Promise<SubSessionSwitches> {
    const { model, effort, models } = tab.controls;
    const hasFast = models.find((row) => row.model === model)?.hasFast !== false;
    const sessions = this.of(tab).map((one) => ({
      session: one.session,
      title: one.title,
      ...this.switched(one, { model, effort }, hasFast),
    }));
    await this.runtime.sleep(SWITCH_MS);
    return { sessions };
  }

  private switched(
    one: SubSession,
    to: Runs,
    hasFast: boolean,
  ): Pick<SubSessionSwitch, 'outcome' | 'reason'> {
    if (isSame(one, to)) return { outcome: 'already' };
    if (one.isFast && !hasFast) return { outcome: 'failed', reason: 'noFast' };
    if (one.freeAt > this.runtime.now()) {
      one.next = to;
      return { outcome: 'waiting' };
    }
    Object.assign(one, to);
    return { outcome: 'switched' };
  }

  private of(tab: TabChat): SubSession[] {
    const isNamed = tab.items.some(({ body }) => body.kind === 'user' && NAMED.test(body.text));
    if (!isNamed) return [];
    const now = this.runtime.now();
    const open = this.byTab.get(tab) ?? samples(now);
    this.byTab.set(tab, open);
    for (const one of open) {
      if (one.next && one.freeAt <= now) Object.assign(one, one.next, { next: null });
    }
    return open;
  }
}
