// The scripted turns a word in a prompt asks for, checked before the bridge's older ones: a slow
// turn to queue messages against, one of each kind of tool, and two permission requests at once.
import { DECLINED } from './chatRequests';
import type { TurnSession } from './chatTurns';
import { permissionCalls } from './permissionShowcase';
import { bashDetail, hunk, patchDetail } from './toolDetails';
import { showcaseCalls } from './toolShowcase';

const SLOW_TEST_OUTPUT =
  'running 42 tests\ntest result: ok. 42 passed; 0 failed; 0 ignored; finished in 2.04s';

/** 「很慢」: the slow turn at this pace, about a minute and a half. */
const LONG_PACE = 7.5;

const SLOW_HUNK = [
  ' pub fn needs_refresh(token: &Token, now: u64) -> bool {',
  '-    token.expires_at <= now',
  '+    token.expires_at <= now + REFRESH_MARGIN',
  ' }',
];

/** The person's word, in Chinese or in English, for each turn. */
interface Trigger {
  chinese: string;
  english: RegExp;
  play: () => void;
}

export function createChatScripts(session: TurnSession) {
  const { event, later } = session;
  const say = (turn: string, block: string, text: string) =>
    event({ kind: 'text', turn, block, text });
  const start = (id: string, tool: string, input: unknown) =>
    event({ kind: 'tool_start', id, tool, input, agent: null });
  const end = (id: string, isError: boolean, text: string, detail?: unknown) =>
    event({ kind: 'tool_end', id, isError, text, agent: null, ...(detail ? { detail } : {}) });
  const conclude = (turn: string) =>
    event({ kind: 'turn_end', turn, reason: 'answer', detail: '' });

  /**
   * Twelve seconds of work, something new every second, and nothing to answer; `pace` stretches
   * it, for a turn long enough to wait for.
   */
  const slow = (pace = 1) => {
    const turn = session.begin();
    const serial = session.serial();
    const test = `tool-slow-test-${serial}`;
    const edit = `tool-slow-edit-${serial}`;
    const auth = `${session.cwd()}/src/auth.rs`;
    const steps: readonly [number, () => void][] = [
      [
        300,
        () =>
          event({
            kind: 'thinking',
            turn,
            block: '0.0',
            text: '這件事要花一點時間，我一步一步來。',
          }),
      ],
      [1000, () => say(turn, '0.1', '我先跑一次完整的測試，看看現在的狀態。')],
      [
        1500,
        () => start(test, 'Bash', { command: 'cargo test --workspace', description: '跑完整測試' }),
      ],
      [2000, () => event({ kind: 'tokens', output: 240 })],
      [3000, () => event({ kind: 'tokens', output: 480 })],
      [3500, () => end(test, false, SLOW_TEST_OUTPUT, bashDetail(SLOW_TEST_OUTPUT))],
      [4000, () => say(turn, '1.0', '測試都過了。接著改 `src/auth.rs`，')],
      [5000, () => say(turn, '1.0', '讓 token 在到期前就先更新。')],
      [
        5500,
        () =>
          start(edit, 'Edit', {
            file_path: auth,
            old_string: '    token.expires_at <= now',
            new_string: '    token.expires_at <= now + REFRESH_MARGIN',
          }),
      ],
      [
        6000,
        () =>
          end(
            edit,
            false,
            `The file ${auth} has been updated.`,
            patchDetail(auth, [hunk(21, 21, SLOW_HUNK)]),
          ),
      ],
      [7000, () => say(turn, '2.0', '改好了：\n\n')],
      [8000, () => say(turn, '2.0', '- 到期前 60 秒就先更新\n')],
      [9000, () => say(turn, '2.0', '- 更新失敗時回到登入畫面\n')],
      [10_000, () => say(turn, '2.0', '- 42 個測試全部通過\n\n')],
      [11_000, () => say(turn, '2.0', '這一輪刻意放慢，方便試試排隊、收回、停止和立即送出。')],
      [12_000, () => conclude(turn)],
    ];
    for (const [at, step] of steps) later(turn, at * pace, step);
  };

  /** One call of each kind, each ended with what it gave back. */
  const tools = () => {
    const turn = session.begin();
    const serial = session.serial();
    const calls = showcaseCalls(session.cwd());
    later(turn, 200, () => say(turn, '0.0', '我把每一種工具都跑一次，讓你看看它們的樣子。'));
    calls.forEach((call, index) => {
      const id = `tool-${call.key}-${serial}`;
      const at = 400 + index * 250;
      later(turn, at, () => start(id, call.tool, call.input));
      later(turn, at + 150, () => end(id, call.isError, call.text, call.detail));
    });
    const done = 400 + calls.length * 250;
    later(turn, done, () =>
      say(turn, '1.0', '以上就是每一種工具的樣子；clippy 那一步失敗是刻意的。'),
    );
    later(turn, done + 100, () => conclude(turn));
  };

  /** Two calls that each need the person's word, asked at the same time. */
  const permission = () => {
    const turn = session.begin();
    const serial = session.serial();
    const calls = permissionCalls(session.cwd());
    const keys = ['migration', 'config'] as const;
    const outcomes = new Map<(typeof keys)[number], boolean>();
    const finish = () => {
      const isMigrated = outcomes.get('migration') === true;
      const isConfigured = outcomes.get('config') === true;
      const summary =
        isMigrated && isConfigured
          ? '遷移完成：128 個 token 裡有 3 個快到期；設定也改成提前 60 秒更新、最多重試 3 次。'
          : isMigrated
            ? '遷移完成了；設定檔先不改。'
            : isConfigured
              ? '設定改好了；遷移先不跑。'
              : '好，兩件事都先不做。';
      say(turn, '1.0', summary);
      conclude(turn);
    };
    later(turn, 200, () =>
      say(turn, '0.0', '這一步要跑一段資料遷移的腳本，也要改設定檔；兩件事都需要你同意。'),
    );
    later(turn, 400, () => {
      for (const key of keys) start(`tool-${key}-${serial}`, calls[key].tool, calls[key].input);
      keys.forEach((key, index) => {
        const call = calls[key];
        const id = `tool-${key}-${serial}`;
        const request = {
          id: `${serial}-${index + 1}`,
          turn,
          kind: 'permission' as const,
          tool: call.tool,
          input: call.input,
          canRemember: true,
          suggestions: call.suggestions,
          notice: `Claude needs your permission to use ${call.tool}`,
          place: session.place(),
        };
        session.requests.open(request, (isAllowed, message) => {
          later(turn, isAllowed ? 300 : 0, () => {
            if (isAllowed) end(id, false, call.text, call.detail);
            else end(id, true, message || DECLINED);
            outcomes.set(key, isAllowed);
            if (outcomes.size === keys.length) later(turn, 300, finish);
          });
        });
      });
    });
  };

  // The longer word first: 「很慢」 holds 「慢」.
  const triggers: readonly Trigger[] = [
    { chinese: '很慢', english: /very slow/i, play: () => slow(LONG_PACE) },
    { chinese: '慢', english: /slow/i, play: () => slow() },
    { chinese: '工具', english: /tools/i, play: tools },
    { chinese: '權限', english: /permission/i, play: permission },
  ];

  return {
    /** Plays the turn a word in `prompt` asks for; false when it names none of these. */
    play(prompt: string): boolean {
      const trigger = triggers.find(
        ({ chinese, english }) => prompt.includes(chinese) || english.test(prompt),
      );
      trigger?.play();
      return trigger !== undefined;
    },
  };
}
