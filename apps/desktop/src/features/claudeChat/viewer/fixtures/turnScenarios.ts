// Turns as `chatModel.test.ts` and `chatModel.turns.test.ts` play them, and the events
// `crates/cm-chat/tests/conversation_turns.rs` expects of the engine for the same lines.
import { announceWorktree } from '../../chatModel';
import { cutUtf8, MAX_ASSISTANT_ITEM_BYTES, MAX_TOOL_OUTPUT_BYTES } from '../limits';
import { iso, START_MS as T } from './daemonLog';
import { headAndTail } from './engineCuts';
import {
  assistantBody,
  ended,
  noticeBody,
  text,
  thinking,
  toolBody,
  toolEnd,
  toolStart,
  turnEnd,
  turnStart,
  user,
  userBody,
} from './messages';
import type { Parity } from './parity';

export interface Scenario {
  name: string;
  play(p: Parity): void;
}

export const streaming: Scenario = {
  name: 'streams thinking and text, counts tokens and ends the turn',
  play(p) {
    const { log } = p;
    p.at(T + 100).app((state) => ({ ...state, awaitingTurn: true }));
    log.setStatus({ state: 'replying' });
    p.check('a message on its way');

    p.at(T + 200).event(user('Explain the parser'));
    log.add('user-1', userBody('Explain the parser'));
    p.at(T + 300).event(turnStart('t1'));
    log.setStatus({ turnStartedAt: iso(T + 300) });
    p.check('the turn started');

    p.at(T + 400).event(thinking('t1', '0', 'Let me look'));
    log.add('think-t1-0', { kind: 'thinking', text: 'Let me look', isStreaming: true });
    p.at(T + 600).event(thinking('t1', '0', ' at it.'));
    log.append('think-t1-0', ' at it.');
    p.at(T + 800).event(text('t1', '1', 'The parser'));
    log.close('think-t1-0', T + 600);
    log.add('text-t1-1', assistantBody('The parser'));
    // Two pieces within 100 ms go out as one, numbered at the first one's time.
    p.at(T + 850).event(text('t1', '1', ' reads tokens'));
    p.at(T + 900).event(text('t1', '1', ' one at a time.'));
    log.append('text-t1-1', ' reads tokens one at a time.', T + 850);
    p.desktop({ streamChars: 11 + 7 + 10 + 13 + 15 });
    p.check('in the middle of the answer');

    p.at(T + 1000).event({ kind: 'tokens', output: 42 });
    log.setStatus({ turnTokens: 42 });
    p.desktop({ streamChars: 0 });
    const usage = { input: 10, output: 42, cacheRead: 5, cacheWrite: 1 };
    p.at(T + 1500).event(turnEnd('t1', 'done', { durationMs: 1200, usage, costUsd: 0.01 }));
    log.close('text-t1-1');
    log.add('summary-2', {
      kind: 'turnEnd',
      reason: 'done',
      files: [],
      durationMs: 1200,
      tokens: usage,
      costUsd: 0.01,
    });
    log.setStatus({ state: 'idle' }, ['turnStartedAt']);
    p.check('the turn ended');

    p.seen().reload();
    p.check('another window opens it from a snapshot');
  },
};

export const tools: Scenario = {
  name: 'runs calls, a refused one and one with a long output, and sums up the files',
  play(p) {
    const { log } = p;
    p.at(T + 100).event(user('Fix the bug'));
    log.add('user-1', userBody('Fix the bug'));
    p.at(T + 200).event(turnStart('t1'));
    log.setStatus({ state: 'replying', turnStartedAt: iso(T + 200) });

    const read = { file_path: '/work/src/a.ts' };
    p.at(T + 300).event(toolStart('r1', 'Read', read));
    log.add('r1', toolBody('r1', 'Read', 'read', read, 'a.ts'));
    p.at(T + 400).event(toolEnd('r1', { text: 'line1\nline2' }));
    log.change('r1', (body) => ended(body, { output: 'line1\nline2', endedAt: iso(T + 400) }));

    const edit = { file_path: '/work/src/a.ts', old_string: 'a', new_string: 'b' };
    const patch = {
      kind: 'patch' as const,
      path: '/work/src/a.ts',
      hunks: [{ oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: ['-a', '+b'] }],
      isNewFile: false,
      cutLines: 0,
    };
    p.at(T + 500).event(toolStart('e1', 'Edit', edit));
    log.add('e1', toolBody('e1', 'Edit', 'edit', edit, 'a.ts', 'r1'));
    p.check('a call runs');
    p.at(T + 700).event(toolEnd('e1', { text: 'Updated', detail: patch }));
    const change = { path: '/work/src/a.ts', added: 1, removed: 1, isCreated: false };
    log.change('e1', (body) =>
      ended(body, { output: 'Updated', fileChange: change, detail: patch, endedAt: iso(T + 700) }),
    );

    const refusal = 'Path ../other/x is isolated in the worktree; it was not read.';
    p.at(T + 800).event(toolStart('b1', 'Bash', { command: 'cat ../other/x' }));
    log.add(
      'b1',
      toolBody('b1', 'Bash', 'command', { command: 'cat ../other/x' }, 'cat ../other/x', 'r1'),
    );
    p.at(T + 900).event(toolEnd('b1', { isError: true, text: refusal }));
    log.change('b1', (body) =>
      ended(body, { state: 'error', output: refusal, isBlocked: true, endedAt: iso(T + 900) }),
    );

    const long = Array.from({ length: 20_000 }, (_, index) => String(index + 1)).join('\n');
    p.at(T + 1000).event(toolStart('b2', 'Bash', { command: 'seq 1 20000' }));
    log.add(
      'b2',
      toolBody('b2', 'Bash', 'command', { command: 'seq 1 20000' }, 'seq 1 20000', 'r1'),
    );
    p.at(T + 1300).event(toolEnd('b2', { text: long }));
    log.change('b2', (body) =>
      ended(body, {
        output: headAndTail(long, MAX_TOOL_OUTPUT_BYTES),
        outputTotal: new TextEncoder().encode(long).length,
        endedAt: iso(T + 1300),
      }),
    );

    p.at(T + 1400).event(text('t1', '3', 'Fixed.'));
    log.add('text-t1-3', assistantBody('Fixed.'));
    p.desktop({ streamChars: 'Fixed.'.length });
    p.at(T + 1600).event(turnEnd('t1'));
    log.close('text-t1-3');
    log.add('summary-2', { kind: 'turnEnd', reason: 'done', files: [change], durationMs: 1400 });
    log.setStatus({ state: 'idle' }, ['turnStartedAt']);
    p.check('the calls settled and the turn ended', ['longToolOutput']);

    p.seen().reload();
    p.check('another window opens it from a snapshot', ['longToolOutput']);
  },
};

export const notices: Scenario = {
  name: 'tells of a failed hand-over, lost events, a command, a failed and a stopped turn',
  play(p) {
    const { log } = p;
    p.at(T + 50).app((state) => ({ ...state, awaitingTurn: true }));
    log.setStatus({ state: 'replying' });
    p.at(T + 100).event(user('Go'));
    log.add('user-1', userBody('Go'));
    p.at(T + 200).event(turnStart('t1'));
    log.setStatus({ turnStartedAt: iso(T + 200) });

    p.at(T + 300).event({ kind: 'notice', code: 'submit_failed', detail: 'The box was busy' });
    log.add('notice-2', noticeBody('submit_failed', { detail: 'The box was busy' }));
    p.at(T + 400).event({ kind: 'gap', lost: 3 });
    log.add('notice-3', noticeBody('events_lost', { lost: '3' }));
    p.at(T + 500).event({
      kind: 'command_output',
      name: 'compact',
      args: '',
      text: 'Compacted the conversation.',
    });
    log.add('command-4', { kind: 'command', name: 'compact', text: 'Compacted the conversation.' });
    p.at(T + 900).event(turnEnd('t1', 'error', { detail: 'weekly limit' }));
    log.add('notice-5', noticeBody('turn_error', { detail: 'weekly limit' }));
    log.add('summary-6', { kind: 'turnEnd', reason: 'error', files: [], durationMs: 700 });
    log.setStatus({ state: 'failed' }, ['turnStartedAt']);
    p.check('a turn that failed, and what it said');

    p.at(T + 1000).event(user('Try again'));
    log.add('user-7', userBody('Try again'));
    p.at(T + 1100).event(turnStart('t2'));
    log.setStatus({ state: 'replying', turnStartedAt: iso(T + 1100) });
    p.at(T + 1200).event(toolStart('b1', 'Bash', { command: 'sleep 100' }));
    log.add('b1', toolBody('b1', 'Bash', 'command', { command: 'sleep 100' }, 'sleep 100'));
    p.at(T + 1500).event(turnEnd('t2', 'aborted'));
    log.change('b1', (body) =>
      body.kind === 'tool' ? { ...body, state: 'stopped', endedAt: iso(T + 1500) } : body,
    );
    log.add('notice-8', noticeBody('turn_stopped'));
    log.add('summary-9', { kind: 'turnEnd', reason: 'stopped', files: [], durationMs: 400 });
    log.setStatus({ state: 'idle' }, ['turnStartedAt']);
    p.check('a turn that was stopped');
  },
};

export const longAnswer: Scenario = {
  name: 'starts in a new worktree and gives an answer longer than an item holds',
  play(p) {
    const { log } = p;
    p.at(T + 50).app((state) =>
      announceWorktree(state, {
        change: 'created',
        name: 'feature-x',
        branch: 'worktree-feature-x',
        base: 'fresh',
        defaultBranch: 'main',
      }),
    );
    log.addFirst('worktree-start', {
      kind: 'worktree',
      change: 'created',
      name: 'feature-x',
      branch: 'worktree-feature-x',
      base: 'fresh',
      defaultBranch: 'main',
    });
    p.at(T + 100).event(user('Write it all'));
    log.add('user-1', userBody('Write it all'));
    p.at(T + 200).event(turnStart('t1'));
    log.setStatus({ state: 'replying', turnStartedAt: iso(T + 200) });

    const answer = 'word '.repeat(14 * 1024);
    const held = cutUtf8(answer, MAX_ASSISTANT_ITEM_BYTES);
    p.at(T + 400).event(text('t1', '0', answer));
    log.add('text-t1-0', assistantBody(held));
    p.desktop({ streamChars: answer.length });
    p.at(T + 600).event(turnEnd('t1'));
    log.change('text-t1-0', () => ({
      kind: 'assistant',
      text: held,
      textTotal: answer.length,
      isStreaming: false,
    }));
    log.add('summary-2', { kind: 'turnEnd', reason: 'done', files: [], durationMs: 400 });
    log.setStatus({ state: 'idle' }, ['turnStartedAt']);
    p.check('a long answer in a new worktree', ['longAnswer']);
  },
};

export const TURN_SCENARIOS: readonly Scenario[] = [streaming, tools, notices, longAnswer];
