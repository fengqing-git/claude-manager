import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type {
  CrewActivityKind,
  CrewClosedHow,
  CrewMember,
  CrewProblem,
  CrewStopReason,
  CrewTask,
  CrewTaskState,
  CrewWait,
  CrewWorker,
} from '@/ipc/types';
import { taskLine, type WordContext, waitWords } from './taskWords';

const AT = '2026-12-01T06:30:00.000Z';

function task(state: CrewTaskState, patch: Partial<CrewTask> = {}): CrewTask {
  return {
    id: 't00009',
    goal: 'o00001',
    project: 'g1cmdv',
    title: '登入頁',
    member: 'm3back',
    memberName: '後端',
    worker: { agent: 'a1cx' },
    workerName: 'Codex',
    state,
    next: 'itself',
    workspace: 'own',
    input: { isLive: true, canContinue: true },
    createdAt: AT,
    since: AT,
    ...patch,
  };
}

const worker: CrewWorker = {
  worker: { agent: 'a1cx' },
  name: 'Codex',
  kind: 'codex',
  state: 'ready',
  running: [],
  isLive: true,
};

const member: CrewMember = {
  id: 'm3back',
  name: '後端',
  avatar: { kind: 'icon', icon: 'code', color: 'blue' },
  worker: { agent: 'a1cx' },
  workerName: 'Codex',
  seats: 2,
};

function context(patch: Partial<WordContext> = {}): WordContext {
  return {
    titleOf: (id) => ({ t00001: '資料表', t00002: '權杖' })[id],
    memberOf: () => member,
    workerOf: () => worker,
    clock: () => '14:30',
    isPaused: false,
    ...patch,
  };
}

const t = i18n.t.bind(i18n);
const line = (of: CrewTask, patch: Partial<WordContext> = {}) =>
  taskLine(of, context(patch), t).text;
const tone = (of: CrewTask) => taskLine(of, context(), t).tone;

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('a task at work', () => {
  it.each<[CrewActivityKind, string | undefined, string]>([
    ['starting', undefined, '準備中'],
    ['thinking', undefined, '思考中'],
    ['thinking', '在調深色', '在調深色'],
    ['command', 'cargo test', '執行 cargo test'],
    ['command', undefined, '執行指令'],
    ['tool', 'SignIn.tsx', '處理 SignIn.tsx'],
    ['tool', undefined, '使用工具'],
    ['retrying', undefined, '剛才出錯，正在接著試'],
  ])('%s %s says 「%s」', (kind, text, words) => {
    const of = task('working', { activity: { kind, since: AT, ...(text ? { text } : {}) } });
    expect(line(of)).toBe(words);
    expect(tone(of)).toBe('live');
  });

  it('says so when nothing is known of it yet, and that it pauses after its step', () => {
    expect(line(task('working'))).toBe('進行中');
    expect(line(task('working'), { isPaused: true })).toBe('做完這一步就暫停');
  });

  it('keeps a command over several lines on one', () => {
    expect(
      line(task('working', { activity: { kind: 'command', text: 'cargo\n  test', since: AT } })),
    ).toBe('執行 cargo test');
  });
});

describe('a task that waits', () => {
  const waits = (wait: CrewWait | undefined, patch: Partial<CrewTask> = {}) =>
    task('waiting', { ...(wait ? { wait } : {}), ...patch });

  it.each<[CrewWait | undefined, string]>([
    [{ reason: 'dependency', tasks: ['t00001'] }, '等「資料表」'],
    [{ reason: 'dependency', tasks: ['t00001', 't00002'] }, '等「資料表」等 2 個任務'],
    [{ reason: 'dependency', tasks: ['t99999'] }, '等前面 1 個任務'],
    [{ reason: 'seat' }, '等後端有空'],
    [{ reason: 'resting', until: AT }, 'Codex 休息到 14:30'],
    [{ reason: 'resting' }, 'Codex 休息中'],
    [{ reason: 'memory' }, '記憶體不夠，空出來就開始'],
    [{ reason: 'memory', short: 'computer' }, '這台電腦記憶體不夠，空出來就開始'],
    [{ reason: 'memory', short: 'linux' }, 'Codex 的記憶體不夠，可在帳號設定調高'],
    [{ reason: 'memory', short: 'connections' }, 'Codex 的 MCP 連線滿了，空出來就開始'],
    [{ reason: 'memory', short: 'files' }, '這台電腦開啟的檔案快到上限，降下來就開始'],
    [{ reason: 'capacity', capacity: '建置' }, '等「建置」名額'],
    [{ reason: 'capacity' }, '等名額'],
    [{ reason: 'paused' }, '全部暫停中'],
    [undefined, '排隊中'],
  ])('%j says 「%s」', (wait, words) => {
    expect(line(waits(wait))).toBe(words);
    expect(tone(waits(wait))).toBe('quiet');
  });

  it('is 監工’s to handle once what it waits for stopped', () => {
    expect(line(waits({ reason: 'dependency', tasks: ['t00001'] }, { next: 'lead' }))).toBe(
      '「資料表」停下了，等監工處理',
    );
  });

  it('says the person holds its member rather than that it is busy', () => {
    const held = { ...member, isHeld: true };
    expect(line(waits({ reason: 'seat' }), { memberOf: () => held })).toBe('後端已暫停');
  });

  it.each<[CrewProblem | undefined, string]>([
    ['signed_out', 'Codex 要重新登入'],
    ['program_missing', '找不到 Codex 的程式'],
    ['version_not_allowed', 'Codex 的組織不允許這個版本'],
    ['cannot_start', 'Codex 啟動不了'],
    [undefined, 'Codex 現在不能用'],
  ])('a worker that is unavailable (%s) says 「%s」', (problem, words) => {
    const gone: CrewWorker = { ...worker, state: 'unavailable', ...(problem ? { problem } : {}) };
    expect(line(waits({ reason: 'resting' }), { workerOf: () => gone })).toBe(words);
  });

  it('reads the same for several that share a row', () => {
    expect(waitWords(waits({ reason: 'capacity', capacity: '建置' }), context(), t)).toBe(
      '等「建置」名額',
    );
  });

  it('is the person’s when only they can unblock it', () => {
    expect(tone(waits({ reason: 'resting' }, { next: 'you' }))).toBe('you');
  });
});

describe('a task that asks', () => {
  const question = { id: 'q1', text: '寄信還是\n簡訊？', at: AT };

  it('says what it asks and whom', () => {
    const yours = task('asking', { next: 'you', question: { ...question, to: 'you' } });
    expect(line(yours)).toBe('問你：寄信還是 簡訊？');
    expect(tone(yours)).toBe('you');
    const leads = task('asking', { next: 'lead', question: { ...question, to: 'lead' } });
    expect(line(leads)).toBe('問監工：寄信還是 簡訊？');
    expect(tone(leads)).toBe('quiet');
  });

  it('is brief where the question stands beside it', () => {
    const yours = task('asking', { next: 'you', question: { ...question, to: 'you' } });
    expect(taskLine(yours, context(), t, true).text).toBe('等你回答');
    const leads = task('asking', { next: 'lead', question: { ...question, to: 'lead' } });
    expect(taskLine(leads, context(), t, true).text).toBe('等監工回答');
  });
});

describe('a task that stopped', () => {
  it.each<[CrewStopReason, string, string]>([
    ['quiet', '停下了，沒有回報', 'danger'],
    ['exited', '程式自己結束了', 'danger'],
    ['error', '連續出錯，停下了', 'danger'],
    ['refused', '服務商拒絕了這個要求', 'danger'],
    ['cannot_start', '啟動不了', 'danger'],
    ['by_lead', '監工停下的', 'quiet'],
    ['by_you', '你停下的', 'quiet'],
    ['update', '更新時停下的', 'quiet'],
  ])('%s says 「%s」', (reason, words, how) => {
    const of = task('stopped', { next: 'lead', stop: { reason } });
    expect(line(of)).toBe(words);
    expect(tone(of)).toBe(how);
    const yours = task('stopped', { next: 'you', stop: { reason } });
    expect(line(yours)).toBe(`${words}，等你處理`);
    expect(tone(yours)).toBe('you');
  });

  it('says it stopped when nothing says why', () => {
    expect(line(task('stopped', { next: 'lead' }))).toBe('停下了');
  });
});

describe('a task that is done', () => {
  const done = (patch: Partial<CrewTask>) => task('done', { next: 'lead', ...patch });

  it('says its report’s first words, else whose move it is', () => {
    expect(line(done({ outcome: 'succeeded', summary: '改好了，測試通過。' }))).toBe(
      '改好了，測試通過。',
    );
    expect(line(done({ outcome: 'succeeded' }))).toBe('做完了，等監工收下');
    expect(line(done({ outcome: 'succeeded', next: 'you' }))).toBe('做完了，等你決定');
    expect(tone(done({ outcome: 'succeeded' }))).toBe('ok');
  });

  it('says it did not work out', () => {
    expect(line(done({ outcome: 'failed', summary: '缺權限' }))).toBe('沒做成：缺權限');
    expect(line(done({ outcome: 'failed' }))).toBe('沒做成');
    expect(tone(done({ outcome: 'failed' }))).toBe('danger');
  });
});

describe('a closed task', () => {
  it.each<[CrewClosedHow, string]>([
    ['merged', '已合併'],
    ['accepted', '已收下'],
    ['kept', '已結束，分支留著'],
    ['discarded', '已丟掉'],
  ])('%s says 「%s」', (how, words) => {
    const of = task('closed', { next: 'nobody', closed: { how, by: 'lead', at: AT } });
    expect(line(of)).toBe(words);
    expect(tone(of)).toBe('quiet');
  });

  it('says it ended when nothing says how', () => {
    expect(line(task('closed', { next: 'nobody' }))).toBe('已結束');
  });
});

it('never shows a task’s id', () => {
  const id = /\bt[a-z0-9]{5}\b/;
  const waits: CrewWait[] = [
    { reason: 'dependency', tasks: ['t00001', 't99999'] },
    { reason: 'dependency', tasks: ['t99999'] },
  ];
  for (const wait of waits) expect(line(task('waiting', { wait }))).not.toMatch(id);
});
