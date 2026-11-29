// Transcripts for the sample tasks without a script of their own, and the short runs every task
// can go on with: the sign-in steps a new task plays, and the follow-up after a message.
import type { TeamJob, TeamJobItem } from '../../types';
import { DIM, GREEN, RESET } from '../scripts/ansi';
import {
  fromLeader,
  type JobTranscript,
  notice,
  out,
  type Run,
  type RunEnd,
  Script,
  say,
  started,
  think,
} from './kit';

/** How a helper's output reads: Claude Code's events, Codex's, or a plain program's lines. */
export type Flavor = 'claude' | 'codex' | 'plain';

/** The steps a new task walks through, as the daemon reports them. */
export const STEPS = [
  'Read src/login/LoginForm.tsx',
  'Grep "validateEmail"',
  'Edit src/login/validate.ts',
  'mcp__host__run pnpm test login --reporter=dot',
  'mcp__host__job_read',
  'Edit src/login/LoginForm.test.tsx',
  'Bash git commit -m "Validate the sign-in form"',
];

export const STEPS_SUMMARY = [
  '## 做了什麼',
  '登入表單送出前先檢查 email 格式與密碼長度，錯誤訊息顯示在欄位下方。',
  '',
  '## 改了哪些檔',
  '- `src/login/validate.ts`',
  '- `src/login/LoginForm.tsx`',
  '- `src/login/LoginForm.test.tsx`',
  '',
  '## 驗證',
  '`pnpm test login`：12 passed。',
].join('\n');

const STEP_GAP = 2200;

export function taskText(job: TeamJob): string {
  return `${job.title}。完成後在你的分支 commit，並說明改了什麼、怎麼驗證的。`;
}

/** A tool call that would have given the task its latest step, `Edit src/app.ts` and the like. */
export function toolFromStep(step: string, worktree: string, flavor: Flavor) {
  const space = step.indexOf(' ');
  const name = space < 0 ? step : step.slice(0, space);
  const rest = space < 0 ? '' : step.slice(space + 1);
  const path = `${worktree}/${rest}`;
  switch (name) {
    case 'Read':
    case 'Write':
      return { name, input: { file_path: path } };
    case 'Edit':
      return {
        name,
        input:
          flavor === 'codex'
            ? { file_path: path, changes: [{ path, kind: 'update' }] }
            : { file_path: path, old_string: '', new_string: '' },
      };
    case 'Grep':
      return { name, input: { pattern: rest.replace(/^"|"$/g, '') } };
    case 'Glob':
      return { name, input: { pattern: rest } };
    case 'Bash':
      return { name, input: { command: rest } };
    default:
      return { name, input: rest ? { command: rest, cwd: worktree } : {} };
  }
}

function resultOf(name: string, worktree: string, input: Record<string, unknown>): string {
  if (name === 'Read') return '     1\t// …';
  if (name === 'Edit' || name === 'Write') {
    return `The file ${String(input.file_path ?? worktree)} has been updated successfully.`;
  }
  if (name === 'Grep') return 'Found 2 files\nsrc/login/validate.ts\nsrc/login/LoginForm.tsx';
  if (name.startsWith('mcp__host__'))
    return 'exit code 0 · 1.42 s\nstdout:\n Tests  12 passed (12)';
  if (name === 'Bash') return '[cm/helper 1a2b3c4] Validate the sign-in form\n 3 files changed';
  return '';
}

function ended(job: TeamJob): RunEnd {
  const summary = job.summary ?? STEPS_SUMMARY;
  return { text: summary, summary };
}

/** A task with no script of its own, as far as it got in its state. */
export function genericTranscript(job: TeamJob, flavor: Flavor): JobTranscript {
  const w = job.worktree;
  if (job.state === 'starting') return { past: [fromLeader(taskText(job))] };
  const s = new Script(`${job.id}-r1`);
  const neverStarted = /沒有開始|沒辦法開始/.test(job.note ?? '');
  s.at(
    0,
    ...(neverStarted ? [] : [started(flavor === 'plain' ? undefined : job.model, job.session)]),
    fromLeader(taskText(job)),
  );
  if (neverStarted) {
    s.at(400, notice(job.note ?? '', true));
    return s.done({ isError: true, text: job.note ?? '', summary: job.note ?? '' });
  }
  if (flavor === 'plain') {
    s.at(800, out(`${DIM}> ${job.title}${RESET}`));
    s.at(1200, out('Reading the repository…'));
    s.at(1500, out(`${GREEN}✓${RESET} Found 42 files to consider`));
  } else {
    s.at(900, think('先了解專案結構與相關的檔案，再動手改。'));
    s.at(900, say('我先看一下專案結構和相關的檔案。'));
    s.tool(
      900,
      flavor === 'codex' ? 'Bash' : 'Glob',
      flavor === 'codex' ? { command: 'rg --files src | head -40' } : { pattern: 'src/**/*.ts' },
      'src/index.ts\nsrc/api/client.ts\nsrc/login/LoginForm.tsx\nsrc/login/validate.ts',
      500,
    );
    s.tool(
      900,
      'Read',
      { file_path: `${w}/README.md` },
      '     1\t# app\n     2\t\n     3\tThe app’s web front end.',
      400,
    );
  }
  if (job.step) {
    if (flavor === 'plain') s.at(900, out(job.step));
    else {
      const { name, input } = toolFromStep(job.step, w, flavor);
      s.call(900, name, input);
    }
  }
  if (job.state === 'done') {
    if (flavor === 'plain') s.at(900, out(job.summary ?? ''));
    else s.at(900, say(job.summary ?? STEPS_SUMMARY));
    return s.done(ended(job));
  }
  if (job.state === 'failed') {
    s.at(900, notice(job.note ?? '', true));
    return s.done({ isError: true, text: job.note ?? '', summary: job.note ?? '' });
  }
  return s.done();
}

/** The steps a task just handed over walks through, one every couple of seconds. */
export function stepsRun(job: TeamJob, from = 0): Run {
  const s = new Script(`${job.id}-steps-${Date.now().toString(36)}`);
  STEPS.slice(from).forEach((step, index) => {
    const { name, input } = toolFromStep(step, job.worktree, 'claude');
    const id = s.call(index === 0 ? 0 : STEP_GAP / 2, name, input);
    s.result(STEP_GAP / 2, id, resultOf(name, job.worktree, input as Record<string, unknown>));
  });
  // The last result lands a beat before the end, as the old steps did.
  return s.run({ text: STEPS_SUMMARY, summary: STEPS_SUMMARY });
}

function clip(text: string): string {
  const line = text.replace(/\s+/g, ' ').trim();
  return line.length > 60 ? `${line.slice(0, 60)}…` : line;
}

/** What the helper says on reading a message mid-run. */
export function acknowledge(flavor: Flavor, message: string): TeamJobItem[] {
  if (flavor === 'plain') return [out(`收到新的指示：${clip(message)}`)];
  const said =
    message.trim() === ''
      ? '收到你附上的圖片，我會一併參考。'
      : `收到：「${clip(message)}」，我會照這個調整。`;
  return [
    think(
      flavor === 'codex'
        ? '**Reading the new instruction**\n\nAdjust the plan before the next command.'
        : '使用者在我工作時補充了指示，先照它調整接下來的做法。',
    ),
    say(said),
  ];
}

/**
 * The run after a message: it reads the message, does a little more, and ends; or, for a run
 * that was interrupted, goes on with what it still had to do. Without a message it picks up
 * where it stopped.
 */
export function followUpRun(
  job: TeamJob,
  flavor: Flavor,
  message: string | null,
  rest: Run | null,
): Run {
  const s = new Script(`${job.id}-f${Date.now().toString(36)}`);
  if (message !== null) s.at(1200, ...acknowledge(flavor, message));
  else if (flavor !== 'plain') s.at(1200, think('從暫停的地方接著做。'));
  if (rest) return { beats: [...s.beats, ...rest.beats], end: rest.end };
  return wrapUp(s, job, flavor);
}

/** The few steps a run still under way takes to its end, so what waits for it has one. */
export function wrapUpRun(job: TeamJob, flavor: Flavor): Run {
  return wrapUp(new Script(`${job.id}-w${Date.now().toString(36)}`), job, flavor);
}

function wrapUp(s: Script, job: TeamJob, flavor: Flavor): Run {
  const w = job.worktree;
  if (flavor === 'plain') {
    s.at(1600, out('Applying the change…'));
    s.at(1800, out(`${GREEN}✓${RESET} Done`));
  } else if (flavor === 'codex') {
    s.tool(1600, 'Bash', { command: 'git status --short' }, ' M src/api/client.ts', 600);
    s.tool(
      1800,
      'Edit',
      {
        file_path: `${w}/src/api/client.ts`,
        changes: [{ path: `${w}/src/api/client.ts`, kind: 'update' }],
      },
      'Success. Updated the following files:\nM src/api/client.ts',
      700,
    );
    s.at(1500, say('調整完成並重新驗證，結果寫在報告裡。'));
  } else {
    s.tool(
      1500,
      'Read',
      { file_path: `${w}/src/login/LoginForm.tsx` },
      "     1\timport { useState } from 'react';",
      500,
    );
    s.tool(
      1800,
      'Edit',
      {
        file_path: `${w}/src/login/LoginForm.tsx`,
        old_string: '      <button type="submit" disabled={isBusy}>Sign in</button>',
        new_string:
          '      <button type="submit" disabled={isBusy} aria-busy={isBusy}>\n        Sign in\n      </button>',
      },
      `The file ${w}/src/login/LoginForm.tsx has been updated successfully.`,
      600,
    );
    s.tool(
      1600,
      'mcp__host__run',
      { command: 'pnpm test login --reporter=dot', cwd: w },
      'exit code 0 · 1.38 s\nstdout:\n Tests  12 passed (12)',
      1800,
    );
    s.at(1300, say('改好了，測試照樣全過。'));
  }
  return s.run(ended(job));
}
