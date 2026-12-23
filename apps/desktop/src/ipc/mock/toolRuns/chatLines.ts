// An ordinary conversation with every kind of repeated call: reading and searching, a web search
// with its pages, edits to the same file, the same command run again and again with a failure among
// them, changing and checking by turns, a deletion, a commit, and a build still followed at its end.
import { jobLook, queueLook } from './buildLog';
import {
  answered,
  called,
  edited,
  fetched,
  type Line,
  lookedUp,
  mcp,
  ran,
  read,
  said,
  searched,
  thought,
  wrote,
} from './lines';

export const CHAT_JOB = 'j3';
/** Looks at the build the sample starts with; the rest come while it is open. */
export const CHAT_LOOKS = 9;
export const CHAT_LOOKS_IN_ALL = 34;

const REPORT = 'src/report';
const TEST = `${REPORT}/formatAt.test.ts`;

const FORMAT_AT = `import { localZone } from './timezone';

export function formatAt(at: Date): string {
  return at.toISOString().slice(0, 16).replace('T', ' ');
}

export function formatDay(at: Date): string {
  return at.toISOString().slice(0, 10);
}`;

const vitest = (file: string, passed: number, seconds: string) =>
  [
    ` ✓ ${file} (${passed} tests) ${Math.round(passed * 3.1)}ms`,
    '',
    ' Test Files  1 passed (1)',
    `      Tests  ${passed} passed (${passed})`,
    '   Start at  10:24:18',
    `   Duration  ${seconds}`,
  ].join('\n');

const FAILED_RUN = ` ❯ src/report/exportCsv.test.ts (9 tests | 1 failed) 41ms
   × 导出的表头带着时区 6ms
     → expected '时间' to be '时间（+08:00）'

 FAIL  src/report/exportCsv.test.ts > 导出的表头带着时区
AssertionError: expected '时间' to be '时间（+08:00）'
 ❯ src/report/exportCsv.test.ts:48:21

 Test Files  1 failed (1)
      Tests  1 failed | 8 passed (9)
   Duration  1.12s`;

export function chatLines(root: string): Line[] {
  const at = (path: string) => `${root}/${path}`;
  return [
    said('导出的报表里，时间都早了八小时。找出原因修好、提交，顺便把旧的导出文件清掉。'),
    answered('先看导出是怎么写时间的。'),
    thought('导出从 exportCsv 出去，时间多半在 formatAt 里变成文字，先找谁在用它。'),
    searched(
      'formatAt|toISOString',
      'src',
      'src/report/exportCsv.ts:31:    formatAt(row.createdAt),\nsrc/report/formatAt.ts:4:  return at.toISOString().slice(0, 16)\nsrc/report/formatAt.ts:8:  return at.toISOString().slice(0, 10)',
    ),
    read(
      at(`${REPORT}/exportCsv.ts`),
      "export function exportCsv(rows: Row[]) {\n  const head = ['时间', '项目', '金额'];\n  …",
    ),
    read(at(`${REPORT}/formatAt.ts`), FORMAT_AT),
    ran(
      'git log --oneline -8 -- src/report',
      '4be1a90 refactor(report): 统一时间格式\n9c02d1f feat(report): 导出 CSV\n71ae3c5 fix(report): 金额四舍五入',
    ),
    thought('4be1a90 动过时间格式，看它改了什么。', 4),
    ran(
      'git show --stat 4be1a90',
      'commit 4be1a90\n\n    refactor(report): 统一时间格式\n\n src/report/formatAt.ts | 9 ++++-----',
    ),
    ran(
      'git diff 4be1a90~1 4be1a90 -- src/report/formatAt.ts',
      "-  return format(at, 'yyyy-MM-dd HH:mm', { zone: localZone() });\n+  return at.toISOString().slice(0, 16).replace('T', ' ');",
    ),
    ran(
      "sed -n '1,40p' src/report/timezone.ts",
      'export function localZone(): string {\n  return Intl.DateTimeFormat().resolvedOptions().timeZone;\n}',
    ),
    read(at(TEST), "describe('formatAt', () => {\n  it('写成年月日和时分', () => {"),
    answered(
      '找到了：提交 `4be1a90` 把时间改成用 `toISOString()` 写，它写的永远是世界标准时间，所以比这里早八小时。改以前先确认 CSV 里时区该怎么写，表格软件才读得懂。',
    ),
    lookedUp('CSV 导出 时间 时区 写法 RFC 3339 表格软件', [
      {
        title: 'RFC 3339: Date and Time on the Internet',
        url: 'https://www.rfc-editor.org/rfc/rfc3339',
      },
      {
        title: 'Intl.DateTimeFormat - MDN',
        url: 'https://developer.mozilla.org/docs/Web/JavaScript/Reference/Global_Objects/Intl/DateTimeFormat',
      },
      { title: '在表格里导入日期和时间', url: 'https://sheets.example.com/help/import-dates' },
    ]),
    fetched('https://www.rfc-editor.org/rfc/rfc3339', '时间后面接时区偏移，例如 +08:00。'),
    fetched(
      'https://developer.mozilla.org/docs/Web/JavaScript/Reference/Global_Objects/Intl/DateTimeFormat',
      'timeZoneName: "longOffset" 会写成 GMT+08:00。',
      3,
    ),
    fetched(
      'https://sheets.example.com/help/import-dates',
      '导入时认得「2026-03-02 07:30」，时区要写在表头。',
    ),
    answered('时间照当地写，时区写在表头，人和表格软件都读得懂。现在改。'),
    edited(
      at(`${REPORT}/formatAt.ts`),
      "  return at.toISOString().slice(0, 16).replace('T', ' ');",
      '  return written(partsOf(at, localZone()), true);',
    ),
    edited(
      at(`${REPORT}/formatAt.ts`),
      '  return at.toISOString().slice(0, 10);',
      '  return written(partsOf(at, localZone()), false);',
    ),
    edited(
      at(`${REPORT}/formatAt.ts`),
      "import { localZone } from './timezone';",
      "import { localZone, partsOf, written } from './timezone';",
    ),
    edited(
      at(`${REPORT}/exportCsv.ts`),
      "  const head = ['时间', '项目', '金额'];",
      "  const head = [withZone('时间', localZone()), '项目', '金额'];",
    ),
    wrote(
      at(`${REPORT}/timezone.test.ts`),
      "import { expect, it } from 'vitest';\nimport { offsetOf } from './timezone';\n\nit('写出时区的偏移', () => {\n  expect(offsetOf('Asia/Taipei')).toBe('+08:00');\n});\n",
    ),
    ran(`pnpm vitest run ${TEST}`, vitest(TEST, 12, '1.04s'), { seconds: 3 }),
    ran('pnpm vitest run src/report/exportCsv.test.ts', FAILED_RUN, { seconds: 4, isError: true }),
    thought('表头改了，测试里还是旧的字。更新那一条再跑。', 4),
    ran(
      'pnpm vitest run src/report/exportCsv.test.ts -u',
      vitest('src/report/exportCsv.test.ts', 9, '1.10s'),
      {
        seconds: 4,
      },
    ),
    ran('pnpm vitest run src/report', vitest('src/report', 48, '2.31s'), { seconds: 6 }),
    ran('pnpm vitest run', vitest('src', 512, '38.20s'), { seconds: 41 }),
    ran(
      'pnpm typecheck',
      "src/report/timezone.ts(12,5): error TS2322: Type 'string' is not assignable to type 'Zone'.\nFound 1 error.",
      {
        seconds: 9,
        isError: true,
      },
    ),
    edited(
      at(`${REPORT}/timezone.ts`),
      'export function localZone(): string {',
      'export function localZone(): Zone {',
    ),
    ran('pnpm typecheck', 'Found 0 errors.', { seconds: 9 }),
    ran('rm -rf exports/2025', '', { description: '清掉旧的导出文件' }),
    ran(
      'git commit -am "fix(report): 导出的时间用当地时区"',
      '[main 1f7c2ab] fix(report): 导出的时间用当地时区\n 5 files changed, 22 insertions(+), 7 deletions(-)',
    ),
    answered(
      '修好了，已经提交：导出的时间照当地写，表头写着时区；512 项测试都通过，旧的导出文件也清掉了。最后在电脑上完整编一次，确认安装包里也对。',
    ),
    mcp(
      'host',
      'job_start',
      { command: 'pnpm build:app' },
      `started job ${CHAT_JOB} (pid 48213); read its output with job_read`,
    ),
    called(queueLook),
    ...Array.from({ length: CHAT_LOOKS }, (_, look) => [
      ...(look === 4 ? [thought('还在编，过一会儿再看。', 3)] : []),
      called(jobLook(CHAT_JOB, look, CHAT_LOOKS_IN_ALL)),
    ]).flat(),
  ];
}
