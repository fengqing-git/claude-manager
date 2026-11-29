// The turn that 「尋找」 or "find" in a prompt asks for, to try find in the conversation: the word
// `needle` is only where the view folds things away, in thinking, deep in a long command output
// and in the folded middle of a diff. Its reply never says the word.
import type { TurnSession } from './chatTurns';
import { bashDetail, hunk, patchDetail } from './toolDetails';

/** The word to look for, and the 0-based line of the output that holds it. */
export const NEEDLE = 'needle';
const OUTPUT_LINES = 60;
const OUTPUT_NEEDLE_AT = 46;

/** Sixty lines of a test run, the needle far below what a row shows at first. */
export const FIND_OUTPUT = Array.from({ length: OUTPUT_LINES }, (_, line) =>
  line === OUTPUT_NEEDLE_AT
    ? `test session::${NEEDLE}_in_a_haystack ... ok`
    : `test session::case_${String(line + 1).padStart(2, '0')} ... ok`,
).join('\n');

/**
 * A change of 24 lines into 25: the view shows the first 20 and the last 10 lines of the diff and
 * folds the rest, the needle among them.
 */
function changedLines(): { before: string[]; after: string[]; hunk: string[] } {
  const before: string[] = [];
  const after: string[] = [];
  for (let line = 1; line <= 24; line += 1) {
    before.push(`    let step_${line} = clock.tick(${line});`);
    after.push(`    let step_${line} = clock.advance(${line});`);
    if (line === 12) after.push(`    let ${NEEDLE} = clock.skew();`);
  }
  return {
    before,
    after,
    hunk: [...before.map((line) => `-${line}`), ...after.map((line) => `+${line}`)],
  };
}

export function createFindTurn(session: TurnSession) {
  const { event, later } = session;

  return function findTurn() {
    const turn = session.begin();
    const serial = session.serial();
    const test = `tool-find-test-${serial}`;
    const edit = `tool-find-edit-${serial}`;
    const file = `${session.cwd()}/src/session.rs`;
    const change = changedLines();
    later(turn, 200, () => {
      event({
        kind: 'thinking',
        turn,
        block: '0.0',
        text: `要找的字是 ${NEEDLE}。先跑測試，再把時鐘偏移補進 session.rs。`,
      });
      event({ kind: 'text', turn, block: '0.1', text: '我先跑一次 session 的測試。' });
      event({
        kind: 'tool_start',
        id: test,
        tool: 'Bash',
        input: { command: 'cargo test session::', description: '跑 session 的測試' },
        agent: null,
      });
    });
    later(turn, 700, () => {
      event({
        kind: 'tool_end',
        id: test,
        isError: false,
        text: FIND_OUTPUT,
        agent: null,
        detail: bashDetail(FIND_OUTPUT),
      });
      event({
        kind: 'tool_start',
        id: edit,
        tool: 'Edit',
        input: {
          file_path: file,
          old_string: change.before.join('\n'),
          new_string: change.after.join('\n'),
        },
        agent: null,
      });
    });
    later(turn, 1100, () => {
      event({
        kind: 'tool_end',
        id: edit,
        isError: false,
        text: `The file ${file} has been updated.`,
        agent: null,
        detail: patchDetail(file, [hunk(40, 40, change.hunk)]),
      });
      event({ kind: 'tokens', output: 620 });
      event({
        kind: 'text',
        turn,
        block: '1.0',
        text: '要找的字藏在三個收起來的地方：思考、測試輸出的後段，以及 diff 中間摺起來的那一段。按 ⌘F 找找看。',
      });
      event({ kind: 'turn_end', turn, reason: 'answer', detail: '' });
    });
  };
}
