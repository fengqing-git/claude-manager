// Where a new conversation helps a goal that waits, the panel offers one: first where another try
// would stop at the same place, else beside it (docs/crew.md, 駕駛員).
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import type { MockConnection } from '@/ipc/mock';
import { goalIds } from '@/ipc/mock/crew';
import type { MockEngineCase } from '@/ipc/mock/engines';
import type { CrewGoal, CrewGoalWaiting } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { crewMock, turnPersonal } from '../crewTestKit';
import { GoalWaitPanel } from './GoalWaitPanel';

let dispose: (() => void) | null = null;

afterEach(() => {
  dispose?.();
  dispose = null;
  vi.useRealTimers();
});

async function open(
  waiting: Omit<CrewGoalWaiting, 'worker'>,
  patch: Partial<CrewGoal> = {},
  prepare?: (connection: MockConnection) => void,
) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  prepare?.(connection);
  const goal = crew.changeGoal(goalIds.signIn, {
    state: 'waiting',
    chat: undefined,
    waiting: { ...waiting, worker: { worker: { account: '1' }, name: 'Work' } },
    ...patch,
  });
  const view = renderWithProviders(<GoalWaitPanel goal={goal} onSettings={() => undefined} />, {
    connection,
  });
  const call = vi.spyOn(view.connection.client, 'call');
  const panel = await screen.findByRole('status');
  /** Each button's words and look, in order. */
  const buttons = within(panel)
    .getAllByRole('button')
    .map((button) => [button.textContent, button.getAttribute('data-variant')]);
  return { ...view, call, crew, panel, buttons };
}

const ANEW = '開新對話接手';
const AGAIN = '再試一次';
const LARGE = { bytes: 3.6e9, limit: 1e9 };

describe('a goal that waits', () => {
  it('goes on in a new conversation first when Claude Code cannot find its record', async () => {
    const { call, user, panel, buttons } = await open(
      { reason: 'claude_not_ready', why: 'record_not_found' },
      { record: LARGE },
    );
    expect(panel).toHaveTextContent('Claude Code 找不到這段對話的紀錄。');
    // Its size has nothing to do with it.
    expect(panel).not.toHaveTextContent('3.6 GB');
    expect(buttons).toEqual([
      [ANEW, 'primary'],
      [AGAIN, 'card'],
    ]);

    await user.click(within(panel).getByRole('button', { name: ANEW }));
    expect(call).toHaveBeenCalledWith('crew.openGoal', { goal: goalIds.signIn, anew: true });
  });

  it.each([
    ['records_not_mounted', '接上就自動接著做'],
    ['records_account_stopped', '準備好就自動接著做'],
  ] as const)('tries again first while its conversations are away: %s', async (why, said) => {
    const { call, user, panel, buttons } = await open({ reason: 'claude_not_ready', why });
    expect(panel).toHaveTextContent(said);
    expect(buttons).toEqual([
      [ANEW, 'card'],
      [AGAIN, 'primary'],
    ]);

    await user.click(within(panel).getByRole('button', { name: AGAIN }));
    expect(call).toHaveBeenCalledWith('crew.openGoal', { goal: goalIds.signIn });
  });

  it('may go on in a new conversation when its lead cannot be used now', async () => {
    const { panel, buttons } = await open(
      { reason: 'unavailable', detail: 'No conversation found' },
      { record: LARGE },
    );
    expect(panel).toHaveTextContent('No conversation found');
    expect(panel).not.toHaveTextContent('3.6 GB');
    expect(buttons).toEqual([
      ['看陣容', 'card'],
      [ANEW, 'card'],
      [AGAIN, 'primary'],
    ]);
  });

  it('still says how large the record is where that takes Claude Code too long', async () => {
    const { panel, buttons } = await open(
      { reason: 'claude_not_ready', why: 'timed_out' },
      { record: LARGE },
    );
    expect(panel).toHaveTextContent('3.6 GB');
    expect(buttons).toEqual([
      [ANEW, 'primary'],
      [AGAIN, 'card'],
    ]);
  });

  it('is tried again by itself, with nothing to decide, after its sandbox was too busy', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(2026, 11, 23, 14, 28));
    const until = new Date(2026, 11, 23, 14, 30);
    const { call, user, panel, buttons } = await open(
      { reason: 'claude_not_ready', why: 'timed_out', until: until.toISOString() },
      { record: LARGE },
    );
    expect(panel).toHaveTextContent('Work 的沙箱很忙，稍後自動重試');
    expect(panel).toHaveTextContent('14:30 會再試一次');
    // Neither its record nor a new conversation has to do with it.
    expect(panel).not.toHaveTextContent('3.6 GB');
    expect(buttons).toEqual([[AGAIN, 'card']]);

    await user.click(within(panel).getByRole('button', { name: AGAIN }));
    expect(call).toHaveBeenCalledWith('crew.openGoal', { goal: goalIds.signIn });
  });

  it('goes on only when the person says so after they stopped it', async () => {
    const { call, user, panel, buttons } = await open(
      { reason: 'unavailable' },
      { waiting: undefined, record: LARGE },
    );
    expect(panel).toHaveAttribute('data-wait', 'stopped');
    expect(panel).toHaveTextContent(i18n.t('crew.goalWait.stopped'));
    // Nothing is wrong with its lead or its conversation: no lineup, no new conversation.
    expect(buttons).toEqual([['繼續', 'primary']]);

    await user.click(within(panel).getByRole('button', { name: '繼續' }));
    expect(call).toHaveBeenCalledWith('crew.openGoal', { goal: goalIds.signIn });
  });

  it('names Codex, not Claude Code, where an account’s Codex leads it', async () => {
    const codex = { worker: { codex: ids.personal }, name: 'Personal · Codex' };
    const waiting: CrewGoalWaiting = {
      reason: 'claude_not_ready',
      why: 'timed_out',
      worker: codex,
    };
    const { panel } = await open(waiting, { waiting, record: LARGE });
    expect(panel).toHaveTextContent('Personal 的 Codex 沒有準備好');
    expect(panel).toHaveTextContent('3.6 GB，Codex 要整份讀完才準備得好');
    expect(panel).not.toHaveTextContent('Claude Code');
  });

  it('signs in to that Codex in its place, and goes on once it is done', async () => {
    const codex = { worker: { codex: ids.personal }, name: 'Personal · Codex' };
    const waiting: CrewGoalWaiting = { reason: 'signed_out', worker: codex };
    const { call, user, panel } = await open(waiting, { waiting }, ({ scenarios }) =>
      scenarios.codex.play(2, 'ended'),
    );
    expect(panel).toHaveTextContent('Personal 的 Codex 要重新登入');
    await user.click(await within(panel).findByRole('button', { name: '登入 Codex' }));
    expect(await screen.findByRole('dialog', { name: '登入 Personal 的 Codex' })).toBeVisible();
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('crew.openGoal', { goal: goalIds.signIn }),
    );
  });

  it.each<[MockEngineCase, string, string]>([
    ['desktopApi', '在桌面版用 API 登入，協作用不了', '要另外登入 Claude 帳號'],
    ['cliTerminal', '只在終端機裡用 API 登入，協作讀不到', '~/.claude/settings.json'],
  ])('says what its lead’s sign-in lacks, and what helps: %s', async (which, title, helps) => {
    const lead = { worker: { account: ids.personal }, name: 'Personal' };
    const waiting: CrewGoalWaiting = { reason: 'signed_out', worker: lead };
    const { panel } = await open(waiting, { waiting }, ({ scenarios }) =>
      scenarios.engines(2, which),
    );
    await waitFor(() =>
      expect(within(panel).getByRole('heading')).toHaveTextContent(`Personal 的 Claude ${title}`),
    );
    expect(panel).toHaveTextContent(helps);
    expect(panel).not.toHaveTextContent('要重新登入');
    expect(await within(panel).findByRole('button', { name: '登入 CLI' })).toBeInTheDocument();
  });

  it('says that its lead’s key was refused, where to change it, and what was answered', async () => {
    const lead = { worker: { account: ids.personal }, name: 'Personal' };
    const detail = 'Invalid API key · Fix external API key';
    const waiting: CrewGoalWaiting = { reason: 'signed_out', worker: lead, detail };
    const { panel } = await open(waiting, { waiting }, ({ scenarios }) =>
      scenarios.engines(2, 'cliApi'),
    );
    await waitFor(() =>
      expect(within(panel).getByRole('heading')).toHaveTextContent(
        'Personal 的 Claude 的金鑰沒有被接受',
      ),
    );
    expect(panel).toHaveTextContent(
      '請檢查 ~/.claude/settings.json 或環境變數裡的金鑰和閘道網址。',
    );
    expect(panel).toHaveTextContent(detail);
    expect(panel).not.toHaveTextContent('登入');
  });

  it.each<[string, MockEngineCase, string]>([
    ['with a key since', 'cliApiBefore', 'Personal 的 Claude 的登入沒通過'],
    ['with a key in a terminal alone', 'cliEndedTerminal', 'Personal 的 Claude 要重新登入'],
  ])('blames no key for its lead’s sign-in that ended, %s', async (_, which, title) => {
    const lead = { worker: { account: ids.personal }, name: 'Personal' };
    const detail = 'Login expired · Please run /login';
    const waiting: CrewGoalWaiting = { reason: 'signed_out', worker: lead, detail };
    const { panel, queryClient } = await open(waiting, { waiting }, ({ scenarios }) =>
      scenarios.engines(2, which),
    );
    await waitFor(() => expect(within(panel).getByRole('heading')).toHaveTextContent(title));
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(within(panel).getByRole('heading')).toHaveTextContent(title);
    expect(panel).toHaveTextContent(detail);
    expect(panel).not.toHaveTextContent('settings.json');
  });

  it.each<[MockEngineCase, string]>([
    ['cliApi', '如果還是這樣，請檢查 ~/.claude/settings.json 或環境變數裡的金鑰和閘道網址。'],
    [
      'cliToken',
      '如果還是這樣，請檢查 ~/.claude/settings.json 或環境變數裡的長期權杖，過期了就換一個新的。',
    ],
  ])(
    'says where to look where its lead’s key may be what was refused: %s',
    async (which, helps) => {
      const lead = { worker: { account: ids.personal }, name: 'Personal' };
      const detail = 'Not logged in · Please run /login';
      const waiting: CrewGoalWaiting = { reason: 'signed_out', worker: lead, detail };
      const { panel } = await open(waiting, { waiting }, ({ scenarios }) =>
        scenarios.engines(2, which),
      );
      expect(await within(panel).findByText(helps)).toBeVisible();
      expect(within(panel).getByRole('heading')).toHaveTextContent(
        'Personal 的 Claude 的登入沒通過',
      );
      expect(within(panel).getByText(detail)).toBeVisible();
    },
  );

  const START_FIRST = '如果已經在 settings.json 裡設好金鑰，先啟動這個帳號，就會重新讀取。';

  it.each<MockEngineCase>(['cliEnded', 'nobody'])(
    'says that a key set since is read once its lead’s account starts, while that is off: %s',
    async (which) => {
      const lead = { worker: { account: ids.personal }, name: 'Personal' };
      const detail = 'Login expired · Please run /login';
      const waiting: CrewGoalWaiting = { reason: 'signed_out', worker: lead, detail };
      const { crew, panel, queryClient } = await open(waiting, { waiting }, ({ scenarios }) =>
        scenarios.engines(2, which),
      );
      await within(panel).findByRole('button', { name: '登入 CLI' });
      await waitFor(() => expect(queryClient.isFetching()).toBe(0));
      expect(panel).not.toHaveTextContent('settings.json');

      turnPersonal(crew, 'stopped');
      expect(await within(panel).findByText(START_FIRST)).toBeVisible();
      expect(within(panel).getByRole('heading')).toHaveTextContent('Personal 的 Claude 要重新登入');
      expect(within(panel).getByText(detail)).toBeVisible();
      turnPersonal(crew, 'running');
      await waitFor(() => expect(within(panel).queryByText(START_FIRST)).toBeNull());
    },
  );

  it.each<MockEngineCase>(['cliKeyDeclined', 'cliEndedKeyDeclined'])(
    'asks its lead to sign in again, and says that its key was declined: %s',
    async (which) => {
      const lead = { worker: { account: ids.personal }, name: 'Personal' };
      const waiting: CrewGoalWaiting = { reason: 'signed_out', worker: lead };
      const { panel } = await open(waiting, { waiting }, ({ scenarios }) =>
        scenarios.engines(2, which),
      );
      await waitFor(() => expect(panel).toHaveTextContent('這個帳號設了 API 金鑰'));
      expect(within(panel).getByRole('heading')).toHaveTextContent('Personal 的 Claude 要重新登入');
      expect(await within(panel).findByRole('button', { name: '登入 CLI' })).toBeInTheDocument();
    },
  );

  it.each<[string, CrewGoalWaiting, Partial<CrewGoal>, string[]]>([
    ['its lead is gone', { reason: 'unavailable', why: 'gone' }, {}, ['看陣容', AGAIN]],
    ['a question is open', { reason: 'claude_not_ready', why: 'code_mode' }, {}, [AGAIN]],
    ['its key is asked about', { reason: 'claude_not_ready', why: 'api_key' }, {}, [AGAIN]],
    [
      'it has no conversation yet',
      { reason: 'claude_not_ready', why: 'record_not_found' },
      { session: undefined },
      [AGAIN],
    ],
    [
      'it has none yet and its lead cannot be used',
      { reason: 'unavailable' },
      { session: undefined },
      ['看陣容', AGAIN],
    ],
  ])('is offered no new conversation when %s', async (_, waiting, patch, words) => {
    const { buttons } = await open(waiting, patch);
    expect(buttons.map(([said]) => said)).toEqual(words);
  });
});
