// The saved conversations of the mock's first worktrees. Claude Code keeps a worktree's sessions
// under the worktree's own directory, so the folder's recent conversations never list them: only
// the worktree list leads here.
import { HOME } from '../fixtures';

const WORKTREES = `${HOME}/Developer/app/.claude/worktrees`;

export const WORKTREE_SESSIONS = {
  fixLogin: '00000000-0000-4000-8000-0000000a0001',
  benchCache: '00000000-0000-4000-8000-0000000a0002',
} as const;

/** Started with `claude --worktree fix-login`: it never entered or left on the way. */
const FIX_LOGIN = () => [
  { k: 'user', text: '登入逾時太短了，在獨立的 worktree 裡修', images: 0 },
  { k: 'text', text: '我先看工作階段的逾時設定。' },
  {
    k: 'tool',
    id: 'w-read',
    name: 'Read',
    input: { file_path: `${WORKTREES}/fix-login/src/session.rs` },
    isError: false,
    output: 'const TIMEOUT: Duration = Duration::from_secs(30);',
  },
  {
    k: 'tool',
    id: 'w-edit',
    name: 'Edit',
    input: {
      file_path: `${WORKTREES}/fix-login/src/session.rs`,
      old_string: 'Duration::from_secs(30)',
      new_string: 'Duration::from_secs(120)',
    },
    isError: false,
    output: 'Updated',
  },
  {
    k: 'tool',
    id: 'w-commit',
    name: 'Bash',
    input: { command: 'git commit -am "Raise the login timeout"', description: 'Commit the fix' },
    isError: false,
    output:
      '[worktree-fix-login 3f9c2ab] Raise the login timeout\n 1 file changed, 1 insertion(+), 1 deletion(-)',
  },
  {
    k: 'text',
    text: '逾時從 30 秒調到 120 秒，已經 commit 在 `worktree-fix-login`。測試還有 3 個檔案改到一半，沒有 commit。',
  },
];

/** Claude went into the worktree itself, out to compare with the main folder, and back in. */
const BENCH_CACHE = () => [
  { k: 'user', text: '量一下新快取的效能，不要動到主要資料夾', images: 0 },
  {
    k: 'tool',
    id: 'w-enter',
    name: 'EnterWorktree',
    input: { name: 'bench-cache' },
    isError: false,
    output: `Created worktree at ${WORKTREES}/bench-cache on branch worktree-bench-cache.`,
  },
  {
    k: 'tool',
    id: 'w-bench',
    name: 'Bash',
    input: { command: 'cargo bench --bench cache', description: 'Run the cache benchmark' },
    isError: false,
    output: 'cache/get   time: [412.3 ns 415.9 ns 419.8 ns]',
  },
  { k: 'text', text: '新的快取每次讀取約 **416 ns**。' },
  { k: 'user', text: '跟主要資料夾現在的版本比呢？', images: 0 },
  {
    k: 'tool',
    id: 'w-exit',
    name: 'ExitWorktree',
    input: { action: 'keep' },
    isError: false,
    output: `Exited worktree. Your work is preserved at ${WORKTREES}/bench-cache on branch worktree-bench-cache.`,
  },
  {
    k: 'tool',
    id: 'w-bench-main',
    name: 'Bash',
    input: { command: 'cargo bench --bench cache', description: 'Run it on the main folder' },
    isError: false,
    output: 'cache/get   time: [633.0 ns 640.2 ns 648.1 ns]',
  },
  {
    k: 'tool',
    id: 'w-back',
    name: 'EnterWorktree',
    input: { path: `${WORKTREES}/bench-cache` },
    isError: false,
    output: `Switched to worktree ${WORKTREES}/bench-cache on branch worktree-bench-cache.`,
  },
  {
    k: 'text',
    text: '主要資料夾是 640 ns，新的快取快了約 35%。兩個 commit 都在 `worktree-bench-cache`，沒有還沒 commit 的修改。',
  },
];

const ITEMS: Record<string, () => unknown[]> = {
  [WORKTREE_SESSIONS.fixLogin]: FIX_LOGIN,
  [WORKTREE_SESSIONS.benchCache]: BENCH_CACHE,
};

/** The items of a worktree's saved session, or null when `id` is not one. */
export function readWorktreeSession(id: string): unknown[] | null {
  return ITEMS[id]?.() ?? null;
}
