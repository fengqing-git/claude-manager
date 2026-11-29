// Personal fixing the sign-in form for Work (t7k2a): a Claude Code helper that is mid-way when the
// mock starts and keeps going for a few minutes, a beat every second or three.
import type { TeamJob } from '../../types';
import { BOLD, CYAN, DIM, GRAY, GREEN, RESET } from '../scripts/ansi';
import {
  fromLeader,
  type JobTranscript,
  numbered,
  type Run,
  Script,
  started,
  think,
  todos,
  toLeader,
} from './kit';
import { FORM, FORM_TEST, VALIDATE, VALIDATE_NEXT, vitest } from './loginFiles';

export const LOGIN_TASK =
  '修正登入頁的表單驗證：送出前檢查 email 格式與密碼長度（至少 8 個字元），錯誤訊息顯示在對應欄位下方，不要再用 alert。補上測試，跑過 `pnpm vitest run src/login` 後 commit。';

/** What the helper asks the main account part-way, through its `message_main_account` tool. */
export const LOGIN_QUESTION = '要不要順便補上密碼強度提示？要的話請再派一個任務給我。';

const LOGIN_END = {
  text: '登入表單送出前會檢查 email 與密碼長度，錯誤顯示在欄位下方；`pnpm vitest run src/login` 10 passed，已 commit。',
  durationMs: 312_000,
  inputTokens: 184_220,
  outputTokens: 9_814,
};
/** Tools and thinking take this much longer than written, for a run of a few minutes. */
const PACE = 1.8;

/** The run the sample task is in the middle of: past up to its edit of validate.ts. */
export function loginTranscript(job: TeamJob): JobTranscript {
  return loginScript(job).playing({ ...LOGIN_END, summary: LOGIN_SUMMARY }, PACE);
}

/** The same run from its start, for a sign-in task just handed over (the chat's 派工 turn). */
export function loginRun(job: TeamJob): Run {
  const run = loginScript(job).run({ ...LOGIN_END, summary: LOGIN_SUMMARY }, PACE);
  // The program's start and the leader's words come from the hand-over itself.
  return { beats: run.beats.slice(1), end: run.end };
}

function loginScript(job: TeamJob): Script {
  const w = job.worktree;
  const s = new Script(`${job.id}-r1`);
  const plan = (steps: readonly ('pending' | 'in_progress' | 'completed')[]) =>
    todos([
      ['讀登入表單與既有的驗證', steps[0] ?? 'pending', '正在讀登入表單與既有的驗證'],
      ['檢查 email 格式與密碼長度', steps[1] ?? 'pending', '正在加上 email 與密碼檢查'],
      ['錯誤顯示在欄位下方，拿掉 alert', steps[2] ?? 'pending', '正在把錯誤移到欄位下方'],
      ['補測試並跑 vitest', steps[3] ?? 'pending', '正在補測試'],
      ['commit', steps[4] ?? 'pending', '正在 commit'],
    ]);

  s.at(0, started(job.model, job.session), fromLeader(LOGIN_TASK));
  s.at(1400, think('先看登入表單現在怎麼送出，再找專案裡有沒有現成的驗證函式，避免寫第二套。'));
  s.stream(1200, 'intro', ['我先看看登入表單目前的寫法，', '再找有沒有現成的驗證函式可以沿用。']);
  s.at(900, plan(['in_progress']));
  s.tool(1100, 'Read', { file_path: `${w}/src/login/LoginForm.tsx` }, numbered(FORM), 500);
  s.tool(
    1600,
    'Grep',
    { pattern: 'validateEmail', path: `${w}/src`, output_mode: 'files_with_matches' },
    'Found 3 files\nsrc/login/validate.ts\nsrc/login/LoginForm.tsx\nsrc/signup/SignupForm.tsx',
    700,
  );
  s.tool(1200, 'Read', { file_path: `${w}/src/login/validate.ts` }, numbered(VALIDATE), 400);
  s.at(
    1800,
    think(
      '`validateEmail` 已經有了，註冊頁也在用，不能改它的行為。密碼長度完全沒檢查，錯誤用 alert 跳出。把兩個檢查集中成 `validateLogin`，回傳每個欄位的錯誤，表單再自己決定怎麼顯示。',
    ),
  );
  s.stream(1300, 'found', [
    '`validateEmail` 已經存在，註冊頁也在用，所以我不動它；',
    '密碼長度目前完全沒檢查，錯誤也是用 `alert` 跳出。',
    '\n\n我會在 `validate.ts` 加一個 `validateLogin`，一次回傳每個欄位的錯誤，表單再把錯誤顯示在欄位下方。',
  ]);
  s.at(1000, plan(['completed', 'in_progress']));
  const editValidate = s.call(1500, 'Edit', {
    file_path: `${w}/src/login/validate.ts`,
    old_string: VALIDATE.split('\n').slice(2).join('\n'),
    new_string: VALIDATE_NEXT,
  });
  s.mark();
  s.result(900, editValidate, `The file ${w}/src/login/validate.ts has been updated successfully.`);
  s.tool(
    2000,
    'Edit',
    {
      file_path: `${w}/src/login/LoginForm.tsx`,
      old_string: "import { validateEmail } from './validate';",
      new_string: "import { type LoginErrors, validateLogin } from './validate';",
    },
    `The file ${w}/src/login/LoginForm.tsx has been updated successfully.`,
    600,
  );
  s.tool(
    2300,
    'Edit',
    {
      file_path: `${w}/src/login/LoginForm.tsx`,
      old_string: "import styles from './LoginForm.module.css';",
      new_string:
        "import styles from './LoginForm.module.css';\n\nconst MESSAGES = {\n  email: { required: '請輸入 Email', invalid: 'Email 格式不正確' },\n  password: { required: '請輸入密碼', tooShort: '密碼至少需要 8 個字元' },\n} as const;",
    },
    `The file ${w}/src/login/LoginForm.tsx has been updated successfully.`,
    600,
  );
  s.at(1100, plan(['completed', 'completed', 'in_progress']));
  s.tool(
    2200,
    'Edit',
    {
      file_path: `${w}/src/login/LoginForm.tsx`,
      old_string:
        "    if (!validateEmail(email)) {\n      alert('Email is not valid');\n      return;\n    }",
      new_string:
        '    const found = validateLogin(email, password);\n    setErrors(found);\n    if (found.email || found.password) return;',
    },
    `The file ${w}/src/login/LoginForm.tsx has been updated successfully.`,
    700,
  );
  s.tool(
    1800,
    'Edit',
    {
      file_path: `${w}/src/login/LoginForm.tsx`,
      old_string: '  const [isBusy, setIsBusy] = useState(false);',
      new_string:
        '  const [isBusy, setIsBusy] = useState(false);\n  const [errors, setErrors] = useState<LoginErrors>({});',
    },
    `The file ${w}/src/login/LoginForm.tsx has been updated successfully.`,
    500,
  );
  s.at(
    1600,
    think(
      '欄位下方的錯誤要讓螢幕閱讀器讀得到：輸入框加 aria-invalid 與 aria-describedby，指向錯誤文字。',
    ),
  );
  s.tool(
    2600,
    'Edit',
    {
      file_path: `${w}/src/login/LoginForm.tsx`,
      old_string:
        '        <input type="email" value={email} onChange={(e) => setEmail(e.target.value)} />\n      </label>',
      new_string:
        '        <input\n          type="email"\n          value={email}\n          aria-invalid={errors.email ? true : undefined}\n          aria-describedby={errors.email ? \'email-error\' : undefined}\n          onChange={(e) => setEmail(e.target.value)}\n        />\n      </label>\n      {errors.email && (\n        <p id="email-error" className={styles.fieldError}>\n          {MESSAGES.email[errors.email]}\n        </p>\n      )}',
    },
    `The file ${w}/src/login/LoginForm.tsx has been updated successfully.`,
    800,
  );
  s.tool(
    2400,
    'Edit',
    {
      file_path: `${w}/src/login/LoginForm.tsx`,
      old_string:
        '        <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} />\n      </label>',
      new_string:
        '        <input\n          type="password"\n          value={password}\n          aria-invalid={errors.password ? true : undefined}\n          aria-describedby={errors.password ? \'password-error\' : undefined}\n          onChange={(e) => setPassword(e.target.value)}\n        />\n      </label>\n      {errors.password && (\n        <p id="password-error" className={styles.fieldError}>\n          {MESSAGES.password[errors.password]}\n        </p>\n      )}',
    },
    `The file ${w}/src/login/LoginForm.tsx has been updated successfully.`,
    800,
  );
  s.tool(
    2100,
    'Edit',
    {
      file_path: `${w}/src/login/LoginForm.module.css`,
      old_string: '.form {\n  display: grid;\n  gap: 12px;\n}',
      new_string:
        '.form {\n  display: grid;\n  gap: 12px;\n}\n\n.fieldError {\n  margin: -6px 0 0;\n  color: var(--color-danger);\n  font-size: 12px;\n}',
    },
    `The file ${w}/src/login/LoginForm.module.css has been updated successfully.`,
    500,
  );
  s.stream(1500, 'shown', [
    '表單改好了：送出時先跑 `validateLogin`，',
    '錯誤顯示在對應欄位下方，輸入框也標上 `aria-invalid`。接著補測試。',
  ]);
  s.at(1200, toLeader(LOGIN_QUESTION));
  s.at(900, plan(['completed', 'completed', 'completed', 'in_progress']));
  s.tool(
    1700,
    'Glob',
    { pattern: 'src/**/*.test.tsx' },
    'src/signup/SignupForm.test.tsx\nsrc/settings/ProfileForm.test.tsx',
    400,
  );
  s.tool(
    1300,
    'Read',
    { file_path: `${w}/src/signup/SignupForm.test.tsx`, limit: 30 },
    numbered(
      "import { render, screen } from '@testing-library/react';\nimport userEvent from '@testing-library/user-event';\nimport { describe, expect, it, vi } from 'vitest';\nimport { SignupForm } from './SignupForm';\n\ndescribe('SignupForm', () => {\n  it('creates the account', async () => {",
    ),
    400,
  );
  s.tool(
    2600,
    'Write',
    { file_path: `${w}/src/login/LoginForm.test.tsx`, content: FORM_TEST },
    `File created successfully at: ${w}/src/login/LoginForm.test.tsx`,
    500,
  );
  s.tool(
    1800,
    'Bash',
    { command: 'pnpm exec tsc --noEmit -p .', description: 'Type-check the project' },
    '',
    2600,
  );
  const red = s.call(1400, 'mcp__host__run', {
    command: 'pnpm vitest run src/login --color',
    cwd: w,
  });
  s.result(3600, red, `exit code 1 · 2.31 s\nstdout:\n${vitest(w, false)}`, true);
  s.at(
    1700,
    think(
      '測試要的是「密碼至少要 8 個字元」，但我在 MESSAGES 寫成「密碼至少需要 8 個字元」。照任務的用字，改元件裡的文案。',
    ),
  );
  s.stream(1200, 'red', ['有一個測試沒過：', '元件裡的文案和測試不一致，我照任務的用字改元件。']);
  s.tool(
    1600,
    'Edit',
    {
      file_path: `${w}/src/login/LoginForm.tsx`,
      old_string: "    tooShort: '密碼至少需要 8 個字元',",
      new_string: "    tooShort: '密碼至少要 8 個字元',",
    },
    `The file ${w}/src/login/LoginForm.tsx has been updated successfully.`,
    500,
  );
  const green = s.call(1500, 'mcp__host__run', {
    command: 'pnpm vitest run src/login --color',
    cwd: w,
  });
  s.result(3400, green, `exit code 0 · 1.98 s\nstdout:\n${vitest(w, true)}`);
  s.at(
    1900,
    think(
      '`validateEmail` 沒改，但註冊頁也用它；整份測試再跑一次，順便跑 lint，確定沒有別的地方受影響。',
    ),
  );
  const all = s.call(1500, 'mcp__host__run', { command: 'pnpm vitest run --color', cwd: w });
  s.result(
    5200,
    all,
    `exit code 0 · 4.87 s\nstdout:\n${BOLD}${CYAN} RUN ${RESET} ${CYAN}v3.2.4 ${RESET}${GRAY}${w}${RESET}\n\n ${GREEN}✓${RESET} src/login/validate.test.ts ${DIM}(6 tests)${RESET}\n ${GREEN}✓${RESET} src/login/LoginForm.test.tsx ${DIM}(4 tests)${RESET}\n ${GREEN}✓${RESET} src/signup/SignupForm.test.tsx ${DIM}(9 tests)${RESET}\n ${GREEN}✓${RESET} src/settings/ProfileForm.test.tsx ${DIM}(12 tests)${RESET}\n ${GREEN}✓${RESET} src/api/client.test.ts ${DIM}(31 tests)${RESET}\n ${GRAY}… 9 more files${RESET}\n\n${DIM} Test Files ${RESET} ${BOLD}${GREEN}14 passed${RESET}${GRAY} (14)${RESET}\n${DIM}      Tests ${RESET} ${BOLD}${GREEN}128 passed${RESET}${GRAY} (128)${RESET}\n${DIM}   Duration ${RESET} 4.62s`,
  );
  s.tool(
    1700,
    'Bash',
    { command: 'pnpm exec biome check src/login', description: 'Lint the sign-in files' },
    'Checked 5 files in 14ms. No fixes applied.',
    1600,
  );
  const build = s.call(1600, 'mcp__host__run', { command: 'pnpm build', cwd: w });
  s.result(
    7200,
    build,
    `exit code 0 · 6.94 s\nstdout:\n${CYAN}vite v7.1.3 ${GREEN}building for production...${RESET}\n${GREEN}✓${RESET} 1342 modules transformed.\n${GRAY}dist/${RESET}${GREEN}index.html                 ${RESET}${BOLD}${GRAY}  0.46 kB${RESET}${GRAY} │ gzip:   0.30 kB${RESET}\n${GRAY}dist/${RESET}${CYAN}assets/index-BdL3fW2c.js   ${RESET}${BOLD}${GRAY}412.18 kB${RESET}${GRAY} │ gzip: 131.02 kB${RESET}\n${GREEN}✓ built in 6.81s${RESET}`,
  );
  s.stream(1300, 'checked', [
    '整份測試 128 個都通過，',
    'lint 和建置也都乾淨。整理一下 diff 就 commit。',
  ]);
  s.at(1000, plan(['completed', 'completed', 'completed', 'completed', 'in_progress']));
  s.tool(
    1500,
    'Bash',
    { command: 'git diff --stat', description: 'Summarize the changes' },
    ' src/login/LoginForm.module.css |  7 +++\n src/login/LoginForm.test.tsx   | 39 +++++++++++\n src/login/LoginForm.tsx        | 41 ++++++++----\n src/login/validate.ts          | 18 +++++\n 4 files changed, 92 insertions(+), 13 deletions(-)',
    500,
  );
  s.tool(
    1800,
    'Bash',
    {
      command:
        'git add -A && git commit -m "Validate the sign-in form before sending" -m "Field errors show under each field; the alert is gone."',
      description: 'Commit the change',
    },
    '[cm/personal/t7k2a 4c1e2b9] Validate the sign-in form before sending\n 4 files changed, 92 insertions(+), 13 deletions(-)\n create mode 100644 src/login/LoginForm.test.tsx',
    900,
  );
  s.at(900, plan(['completed', 'completed', 'completed', 'completed', 'completed']));
  s.stream(1400, 'wrap', [
    '## 做了什麼\n',
    '登入表單送出前先檢查 email 格式與密碼長度（至少 8 個字元），',
    '錯誤訊息顯示在欄位下方，不再跳出 `alert`。\n\n',
    '## 改了哪些檔\n- `src/login/validate.ts`：新增 `validateLogin`\n- `src/login/LoginForm.tsx`\n- `src/login/LoginForm.module.css`\n- `src/login/LoginForm.test.tsx`（新）\n\n',
    '## 驗證\n`pnpm vitest run src/login`：10 passed。',
  ]);
  return s;
}

export const LOGIN_SUMMARY = [
  '## 做了什麼',
  '登入表單送出前先檢查 email 格式與密碼長度，錯誤訊息顯示在欄位下方。',
  '',
  '## 改了哪些檔',
  '- `src/login/validate.ts`',
  '- `src/login/LoginForm.tsx`',
  '- `src/login/LoginForm.test.tsx`',
  '',
  '## 驗證',
  '`pnpm vitest run src/login`：10 passed。',
].join('\n');
