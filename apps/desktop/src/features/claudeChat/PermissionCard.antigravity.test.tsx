// The cards of a conversation with Antigravity: a yes for the rest of the conversation, which the
// daemon keeps, and a no, which ends the turn. Claude's and Codex's are held against them.
import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { CardAsk, DesktopCardInput } from '@/gen/proto';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from './chatStore';
import { RequestCard, type RequestItem, SettledRequest } from './PermissionCard';
import { type AgentTab, closeAgentTabs, openAgentTab } from './viewer/agentTabKit';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const CARD = 'card-1';
const RULE = { code: 'agy_card_session_edits', params: { folder: '/work' }, text: '……' };
const FILE = { file_path: '/work/notes.txt', content: 'one\ntwo\n' };
const WRITE: CardAsk = {
  kind: 'permission',
  tool: 'Write',
  subject: 'notes.txt',
  options: [],
  detail: '/work/notes.txt',
};

function Cards({ tab }: { tab: AgentTab }) {
  const item = useChatStore((state) =>
    state.chats[tab.id]?.items.find((one): one is RequestItem => one.kind === 'request'),
  );
  if (!item) return null;
  return item.state === 'pending' ? (
    <RequestCard tabId={tab.id} item={item} position={1} total={1} onLink={vi.fn()} />
  ) : (
    <SettledRequest tabId={tab.id} item={item} />
  );
}

async function waits(
  provider: Provider,
  words: readonly unknown[] = [],
  canRemember = true,
  { ask = WRITE, input = FILE }: { ask?: CardAsk; input?: Record<string, unknown> } = {},
) {
  const tab = await openAgentTab(provider);
  tab.says((log) => log.add(CARD, { kind: 'card', ask, state: { state: 'pending' } }));
  const cards: DesktopCardInput[] = [
    { card: CARD, canRemember, input },
    ...(words.length > 0
      ? [{ card: `${CARD}/words`, input: words, canRemember: false } as DesktopCardInput]
      : []),
  ];
  tab.shows({ cards });
  const { user } = renderWithProviders(<Cards tab={tab} />);
  const card = await screen.findByRole('region');
  return { tab, user, card };
}

const answers = (tab: AgentTab) => tab.sent().map(({ answer }) => answer);
const REPLACED = '檔案已經有的話，會整個換掉。';
const FOR_ALL = '這段對話都允許';

afterEach(closeAgentTabs);

describe('a yes for the rest of the conversation', () => {
  it('says how far it goes, is sent as such, and leaves a line', async () => {
    const { tab, user, card } = await waits('antigravity', [RULE]);
    expect(card).toHaveTextContent('選「這段對話都允許」以後，修改 /work 裡的檔案不再詢問。');
    await user.click(within(card).getByRole('button', { name: FOR_ALL }));
    expect(answers(tab)).toEqual([{ kind: 'permission', decision: 'allowSession' }]);
    expect(await screen.findByText('已允許：這段對話裡不再詢問')).toBeVisible();
  });

  it('reads the same once it is only what the daemon remembers', async () => {
    const { tab } = await waits('antigravity', [RULE]);
    tab.says((log) =>
      log.change(CARD, (body) => ({
        ...body,
        kind: 'card',
        ask: WRITE,
        state: {
          state: 'answered',
          answer: { kind: 'permission', decision: 'allowSession' },
          by: 'phone',
          at: '2026-12-31T06:35:00Z',
        },
      })),
    );
    expect(await screen.findByText('已允許：這段對話裡不再詢問')).toBeVisible();
  });

  it('is not offered where nothing would be kept', async () => {
    const { card } = await waits('antigravity', [], false);
    expect(within(card).queryByRole('button', { name: FOR_ALL })).toBeNull();
    expect(within(card).getByRole('button', { name: /^允許/ })).toBeVisible();
  });

  it.each(['claude', 'codex'] as const)('is not there with %s', async (provider) => {
    const { card } = await waits(provider);
    expect(within(card).queryByRole('button', { name: FOR_ALL })).toBeNull();
  });
});

describe('what becomes of the file a card would write', () => {
  it.each([
    ['agy_card_overwrites', '會蓋掉這個檔案原來的內容。'],
    ['agy_card_appends', '會接在這個檔案原來的內容後面。'],
  ])('is said once, as it is: %s', async (code, words) => {
    const { card } = await waits('antigravity', [{ code, params: {}, text: '……' }]);
    expect(within(card).getAllByText(words)).toHaveLength(1);
    expect(card).not.toHaveTextContent(REPLACED);
  });

  it('is not made up where the card says nothing of it', async () => {
    const { card } = await waits('antigravity');
    expect(card).not.toHaveTextContent(REPLACED);
  });

  it('is said of Claude’s as before', async () => {
    const { card } = await waits('claude');
    expect(card).toHaveTextContent(REPLACED);
  });
});

describe('a change of a file', () => {
  it('says over what it shows that this is made wherever the file reads so', async () => {
    const { card } = await waits('antigravity', [RULE], true, {
      ask: { ...WRITE, tool: 'Edit' },
      input: {
        file_path: '/work/notes.txt',
        old_string: 'one\ntwo',
        new_string: 'three\nfour',
        replace_all: true,
      },
    });
    const box = within(card).getByRole('group', { name: '完整內容' });
    const said = within(card).getByText('檔案裡每一處都會換。');
    expect(said.compareDocumentPosition(box)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    // Without a count of lines: nobody knows how many places there are.
    expect(box).toHaveTextContent('/work/notes.txt-one-two+three+four');
  });
});

describe('a no with a reason', () => {
  const NOTE = '拒絕以後，這一輪會停下，這句話會當成下一則訊息送出。';

  it('says what becomes of the words, and sends them, with the keyboard alone', async () => {
    const { tab, user, card } = await waits('antigravity');
    within(card).getByRole('button', { name: '拒絕並說明' }).focus();
    await user.keyboard('{Enter}');
    const field = await within(card).findByRole('textbox');
    expect(field).toHaveFocus();
    expect(field).toHaveAccessibleName('告訴 Antigravity 為什麼拒絕');
    expect(field).toHaveAccessibleDescription(NOTE);
    expect(within(card).getByRole('button', { name: '拒絕' })).toBeVisible();
    await user.keyboard('先別動這個檔案');
    expect(within(card).getByRole('button', { name: '拒絕並送出' })).toBeVisible();
    await user.keyboard('{Enter}');
    expect(answers(tab)).toEqual([
      { kind: 'permission', decision: 'deny', note: '先別動這個檔案' },
    ]);
  });

  it('is not offered where a subagent asks: it goes on, and the words would reach nobody', async () => {
    const words = [{ code: 'agy_card_subagent', params: { agent: 'research' }, text: '……' }];
    const { card } = await waits('antigravity', words);
    expect(within(card).queryByRole('button', { name: '拒絕並說明' })).toBeNull();
    expect(within(card).getByRole('button', { name: '拒絕' })).toBeVisible();
  });

  it.each(['claude', 'codex'] as const)('goes on as before with %s', async (provider) => {
    const { user, card } = await waits(provider);
    await user.click(within(card).getByRole('button', { name: '拒絕並說明' }));
    await user.type(await within(card).findByRole('textbox'), 'no');
    expect(card).not.toHaveTextContent(NOTE);
    expect(within(card).getByRole('button', { name: '拒絕' })).toBeVisible();
  });
});

describe('the title of a card', () => {
  // The daemon gives the lines a second time as the call's description, for older versions.
  const LINE = {
    code: 'agy_card_session_tool',
    params: { tool: 'mcp__github__get_issue' },
    text: '選了以後不再問。',
  };
  const ISSUE: CardAsk = {
    kind: 'permission',
    tool: 'mcp__github__get_issue',
    subject: '',
    options: [],
  };

  it('names the tool, and not what the card says under it', async () => {
    const { card } = await waits('antigravity', [LINE], true, {
      ask: ISSUE,
      input: { repo: 'app', description: LINE.text },
    });
    expect(card).toHaveAccessibleName('允許使用 github · get_issue？');
    expect(within(card).queryByText(LINE.text)).toBeNull();
    expect(within(card).getByRole('group', { name: '完整內容' })).toHaveTextContent('repo: app');
  });

  it('stays what another agent’s call says of itself, whatever lines its card has', async () => {
    const { card } = await waits(
      'codex',
      [{ code: 'codex_card_runs', params: { agent: 'Ada' }, text: '……' }],
      false,
      { ask: ISSUE, input: { description: '看一個 issue' } },
    );
    expect(card).toHaveAccessibleName('允許 github · get_issue：看一個 issue？');
  });

  it('is what the call says of itself where the card has no lines', async () => {
    const { card } = await waits('claude', [], false, {
      ask: ISSUE,
      input: { repo: 'app', description: '看一個 issue' },
    });
    expect(card).toHaveAccessibleName('允許 github · get_issue：看一個 issue？');
  });
});
