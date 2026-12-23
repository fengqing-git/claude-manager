// The same for 協作: 駕駛員 reading and messaging its members between cards, commands on the
// computer with a failure among them, and one member at work on its task.
import { jobLook, queueLook } from './buildLog';
import {
  answered,
  called,
  edited,
  type Line,
  mcp,
  ran,
  ranOnHost,
  read,
  said,
  searched,
  thought,
} from './lines';

export const LEAD_JOB = 'j7';
export const LEAD_LOOKS = 7;
export const LEAD_LOOKS_IN_ALL = 26;
export const MEMBER_JOB = 'j2';
export const MEMBER_LOOKS = 5;
export const MEMBER_LOOKS_IN_ALL = 22;

const crew = (tool: string, input: Record<string, unknown>, output: unknown): Line =>
  mcp('crew', tool, input, output);

const task = (id: string, title: string, member: string) => ({ id, title, member });

export function leadLines(): Line[] {
  return [
    said('登录页改版今天收尾。看看大家做到哪里，能合的先合，最后完整编一次给我试。'),
    answered('先看每个人手上的进度。'),
    crew('tasks', {}, { tasks: [] }),
    crew('read', { task: 't00002' }, { task: task('t00002', '登入頁表單樣式', '前端') }),
    crew('read', { task: 't00003' }, { task: task('t00003', '登入狀態與權杖更新', '後端') }),
    thought('失败次数限制那件交了，读完整的报告再决定。', 4),
    crew('read', { task: 't00006' }, { task: task('t00006', '登入失敗次數限制', '後端') }),
    crew('board', { op: 'read' }, { posts: [] }),
    crew(
      'send',
      { task: 't00003', text: '限流那件先合进来，你把目标分支合进自己的分支再继续。' },
      {},
    ),
    crew(
      'merge',
      { tasks: ['t00006'] },
      { results: [{ task: { id: 't00006', title: '登入失敗次數限制' }, result: 'merged' }] },
    ),
    answered('「登入失敗次數限制」合进来了。我在电脑上把检查跑一遍，再决定要不要派别的。'),
    ranOnHost(
      'git log --oneline -5',
      '8a1f0c2 merge: 登入失敗次數限制\n5d3e7b1 feat(auth): 连续失败五次锁十五分钟',
      1,
    ),
    ranOnHost(
      'git diff --stat main',
      ' src/auth/limits.rs | 84 ++++++\n 6 files changed, 212 insertions(+), 18 deletions(-)',
      1,
    ),
    ranOnHost('pnpm typecheck', 'Found 0 errors.', 21),
    ranOnHost(
      'cargo test -p app-auth',
      'running 38 tests\n\nfailures:\n    limits::unlocks_after_a_while\n\ntest result: FAILED. 37 passed; 1 failed; finished in 2.41s',
      34,
      101,
    ),
    thought('锁定的时间用了真的时钟，差一秒就会错。测试自己带假的时钟，再跑一次看是不是偶发。', 5),
    ranOnHost(
      'cargo test -p app-auth -- limits',
      'running 9 tests\n\ntest result: ok. 9 passed; 0 failed; finished in 0.38s',
      12,
    ),
    ranOnHost(
      'cargo test -p app-auth',
      'running 38 tests\n\ntest result: ok. 38 passed; 0 failed; finished in 2.36s',
      33,
    ),
    crew(
      'send',
      { task: 't00006', text: '解锁那条测试偶尔会差一秒，改用测试里的假时钟，改好再交一次。' },
      {},
    ),
    crew('send', { task: 't00002', text: '错误提示的文字以设计稿为准，深色模式也要看过。' }, {}),
    crew('read', { task: 't00004' }, { task: task('t00004', '第三方登入', '後端') }),
    crew('tasks', {}, { tasks: [] }),
    answered('检查过了，有一条测试偶尔会差一秒，已经请后端改。现在完整编一次给你试。'),
    mcp(
      'host',
      'job_start',
      { command: 'cargo build --release' },
      `started job ${LEAD_JOB} (pid 51877); read its output with job_read`,
    ),
    ...Array.from({ length: LEAD_LOOKS }, (_, look) => [
      ...(look === 2 || look === 5 ? [called(queueLook)] : []),
      called(jobLook(LEAD_JOB, look, LEAD_LOOKS_IN_ALL)),
    ]).flat(),
  ];
}

const FORM = 'src/auth/SignInForm.module.css';

export function memberLines(root: string): Line[] {
  const at = (path: string) => `${root}/${path}`;
  const contrast = (description: string, pairs: string, isError = false) =>
    ran(
      "python3 -I - <<'E'\nfrom contrast import ratio\nfor a, b in PAIRS: print(a, b, ratio(a, b))\nE",
      pairs,
      { isError, description },
    );
  return [
    said('登入頁表單樣式。做完跑测试并回报。'),
    answered('先看现在的登录页和样式。'),
    read(at('src/auth/SignInForm.tsx'), 'export function SignInForm() {\n  …'),
    read(at(FORM), '.field { … }\n.error { … }'),
    read(at('src/ui/tokens.css'), ':root { --color-danger: … }'),
    searched(
      'SignInForm',
      'src',
      'src/app/routes.tsx:18:  <SignInForm />\nsrc/auth/SignInForm.tsx:9',
    ),
    answered('表单和错误提示共用一个样式文件，直接在上面改，再算一次深浅色的对比。'),
    edited(
      at(FORM),
      '.field {\n  height: 32px;\n}',
      '.field {\n  height: 36px;\n  border-radius: var(--radius-control);\n}',
    ),
    edited(
      at(FORM),
      '.error {\n  color: red;\n}',
      '.error {\n  color: var(--color-danger);\n  font-size: 13px;\n}',
    ),
    edited(
      at(FORM),
      '.field:focus {\n  outline: none;\n}',
      '.field:focus-visible {\n  outline: 3px solid var(--color-focus);\n}',
    ),
    edited(
      at(FORM),
      '.submit {\n  width: 100%;\n}',
      '.submit {\n  width: 100%;\n  min-height: 36px;\n}',
    ),
    contrast('算错误提示的对比', "ModuleNotFoundError: No module named 'contrast'", true),
    contrast('再算一次错误提示的对比', '#d70015 #ffffff 5.9\n#ff6961 #1e1e20 6.3'),
    contrast('算说明文字的对比', '#636368 #ffffff 5.9\n#aeaeb5 #1e1e20 7.6'),
    mcp('task', 'note', { text: '样式改好了，正在跑测试' }, { ok: true }),
    ran('pnpm vitest run src/auth', ' Test Files  6 passed (6)\n      Tests  64 passed (64)', {
      seconds: 5,
    }),
    ran('pnpm vitest run src/ui', ' Test Files  22 passed (22)\n      Tests  181 passed (181)', {
      seconds: 9,
    }),
    answered('测试都过了。最后编一次，确认打包后的样式也对。'),
    mcp(
      'host',
      'job_start',
      { command: 'pnpm build' },
      `started job ${MEMBER_JOB} (pid 50102); read its output with job_read`,
    ),
    ...Array.from({ length: MEMBER_LOOKS }, (_, look) =>
      called(jobLook(MEMBER_JOB, look, MEMBER_LOOKS_IN_ALL)),
    ),
  ];
}
