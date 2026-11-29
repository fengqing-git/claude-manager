// Codex making the API client retry for Work (ta1x7): reasoning summaries, shell commands and
// file changes by path, as the daemon reads Codex's events. Codex reads no messages mid-run.
import type { TeamJob } from '../../types';
import { BOLD, DIM, GRAY, GREEN, RED, RESET } from '../scripts/ansi';
import { fromLeader, type JobTranscript, Script, say, started, think, todos } from './kit';

const TASK =
  '把 `src/api/client.ts` 改成自動重試：只重試 GET 與冪等的請求，指數退避加上隨機抖動，最多 3 次，遇到 `Retry-After` 要照它等。補上測試，跑 `pnpm vitest run src/api`，在你的分支 commit。';

const CLIENT = `import { ApiError } from './errors';

const BASE = import.meta.env.VITE_API_URL;

export async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const response = await fetch(\`\${BASE}\${path}\`, {
    ...init,
    headers: { 'content-type': 'application/json', ...init.headers },
  });
  if (!response.ok) throw await ApiError.from(response);
  return (await response.json()) as T;
}`;

function vitest(failed: boolean): string {
  return [
    `${BOLD} RUN ${RESET} v3.2.4 ${GRAY}src/api${RESET}`,
    '',
    failed
      ? ` ${RED}❯${RESET} src/api/retry.test.ts ${DIM}(7 tests | ${RESET}${RED}1 failed${RESET}${DIM})${RESET}`
      : ` ${GREEN}✓${RESET} src/api/retry.test.ts ${DIM}(7 tests)${RESET}`,
    ` ${GREEN}✓${RESET} src/api/client.test.ts ${DIM}(31 tests)${RESET}`,
    ...(failed
      ? [
          '',
          `${BOLD}${RED} FAIL ${RESET} src/api/retry.test.ts > waits as long as Retry-After says`,
          `${RED}AssertionError: expected 1000 to be 2000${RESET}`,
          `${GRAY} ❯ src/api/retry.test.ts:58:24${RESET}`,
        ]
      : []),
    '',
    failed
      ? `${DIM}      Tests ${RESET} ${BOLD}${RED}1 failed${RESET}${DIM} | ${RESET}${BOLD}${GREEN}37 passed${RESET}${GRAY} (38)${RESET}`
      : `${DIM}      Tests ${RESET} ${BOLD}${GREEN}38 passed${RESET}${GRAY} (38)${RESET}`,
  ].join('\n');
}

const changed = (path: string, kind: 'add' | 'update' | 'delete') => ({
  file_path: path,
  changes: [{ path, kind }],
});

function plan(done: number) {
  return todos(
    [
      '找出所有送出請求的地方',
      '寫 retry.ts：退避、抖動、Retry-After',
      'client.ts 接上重試',
      '補測試並跑 vitest',
      'commit',
    ].map(
      (content, index) =>
        [content, index < done ? 'completed' : index === done ? 'in_progress' : 'pending'] as const,
    ),
  );
}

export function codexTranscript(job: TeamJob): JobTranscript {
  const w = job.worktree;
  const s = new Script(`${job.id}-r1`);
  s.at(0, started(job.model, '0199b3e1-7a2c-7f10-8c4d-2b9e6f0a1d55'), fromLeader(TASK));
  s.at(
    2200,
    think(
      '**Locating request paths**\n\nI need to find every place the app talks to the API before adding retries, so the policy lives in one spot.',
    ),
  );
  s.at(600, plan(0));
  s.tool(
    1500,
    'Bash',
    { command: 'rg -n "fetch\\(|request<" src/api src/features --glob "!*.test.ts"' },
    // biome-ignore lint/suspicious/noTemplateCurlyInString: source code the command printed.
    "src/api/client.ts:6:  const response = await fetch(`${BASE}${path}`, {\nsrc/features/orders/useOrders.ts:12:  return request<Order[]>('/orders');\nsrc/features/orders/useOrders.ts:20:  return request<Order>(`/orders/${id}`, { method: 'PUT', body });\nsrc/features/profile/api.ts:8:  return request<Profile>('/me');",
    800,
  );
  s.tool(1300, 'Bash', { command: "sed -n '1,80p' src/api/client.ts" }, CLIENT, 500);
  s.at(
    2400,
    think(
      '**Planning the retry policy**\n\nOnly GET, HEAD, OPTIONS and PUT/DELETE with an idempotency key are safe to retry. Backoff 250 ms × 2ⁿ with full jitter, capped at 3 attempts; honor Retry-After in seconds or as an HTTP date.',
    ),
  );
  s.at(
    1200,
    say(
      '所有請求都經過 `request()`，所以重試只要加在那裡。我會另外寫 `retry.ts`：只重試冪等請求，指數退避加抖動，最多 3 次，並照 `Retry-After` 等待。',
    ),
  );
  s.at(500, plan(1));
  s.tool(
    2600,
    'Edit',
    changed(`${w}/src/api/retry.ts`, 'add'),
    'Success. Updated the following files:\nA src/api/retry.ts',
    600,
  );
  s.at(500, plan(2));
  s.tool(
    2300,
    'Edit',
    changed(`${w}/src/api/client.ts`, 'update'),
    'Success. Updated the following files:\nM src/api/client.ts',
    600,
  );
  s.at(500, plan(3));
  s.tool(
    2400,
    'Edit',
    changed(`${w}/src/api/retry.test.ts`, 'add'),
    'Success. Updated the following files:\nA src/api/retry.test.ts',
    600,
  );
  const first = s.call(1800, 'Bash', { command: 'pnpm vitest run src/api' });
  s.mark();
  s.result(4200, first, vitest(true), true);
  s.at(
    2600,
    think(
      '**Fixing Retry-After parsing**\n\nThe header value is seconds, but I multiplied the parsed date path by 1000 twice in one branch. Parse seconds and dates separately.',
    ),
  );
  s.tool(
    2800,
    'Edit',
    changed(`${w}/src/api/retry.ts`, 'update'),
    'Success. Updated the following files:\nM src/api/retry.ts',
    700,
  );
  s.tool(3200, 'Bash', { command: 'pnpm vitest run src/api' }, vitest(false), 4300);
  s.tool(2400, 'Bash', { command: 'pnpm exec tsc --noEmit -p .' }, '', 3800);
  s.at(500, plan(4));
  s.tool(
    2200,
    'Bash',
    {
      command:
        'git add src/api && git commit -m "Retry idempotent API requests with backoff" -m "Honors Retry-After; at most three attempts."',
    },
    `[cm/codex/${job.id} 7be41a0] Retry idempotent API requests with backoff\n 4 files changed, 186 insertions(+), 9 deletions(-)\n create mode 100644 src/api/retry.ts\n create mode 100644 src/api/retry.test.ts`,
    900,
  );
  s.at(500, plan(5));
  s.at(
    2000,
    say(
      '完成：`request()` 會自動重試冪等請求（最多 3 次，指數退避加抖動），遇到 `Retry-After` 照它等待；非冪等的 POST 不重試。新增 `src/api/retry.ts` 與 7 個測試，`pnpm vitest run src/api` 38 個全過，已 commit。',
    ),
  );
  return s.playing(
    {
      text: '`request()` 會自動重試冪等請求並照 `Retry-After` 等待；`pnpm vitest run src/api` 38 passed，已 commit。',
      summary:
        '## 做了什麼\n`request()` 會自動重試冪等請求：最多 3 次，指數退避加隨機抖動，遇到 `Retry-After` 照它等待；POST 不重試。\n\n## 改了哪些檔\n- `src/api/retry.ts`（新）\n- `src/api/client.ts`\n- `src/api/retry.test.ts`（新）\n\n## 驗證\n`pnpm vitest run src/api`：38 passed。',
      inputTokens: 412_880,
      outputTokens: 12_406,
    },
    2,
  );
}
