import { act, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { reconnectMcp, showChatPane } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import { McpServers } from './McpServers';
import type { McpServerState } from './mcpProtocol';

vi.mock('../bridgeSession', () => ({ reconnectMcp: vi.fn(), showChatPane: vi.fn() }));

const TAB = 'tab';
const REFUSED =
  'The MCP server "docs-search" did not connect: ECONNREFUSED: Unable to connect. Is the computer able to access the url?.';
const LONG = `The MCP server "postgres" did not connect: ${'stderr: connect ECONNREFUSED 127.0.0.1:5432 '.repeat(6)}`;

const CONNECTED: McpServerState[] = [
  { name: 'github', status: 'connected', source: 'user', tools: 41, error: '' },
  { name: 'cm-feedback', status: 'connected', source: 'cm', tools: 1, error: '' },
];
const TROUBLE: McpServerState[] = [
  ...CONNECTED,
  { name: 'docs-search', status: 'failed', source: 'session', tools: null, error: REFUSED },
  { name: 'postgres', status: 'failed', source: 'local', tools: null, error: LONG },
  { name: 'linear', status: 'needs_auth', source: 'user', tools: null, error: 'Sign in.' },
  { name: 'figma', status: 'disabled', source: 'user', tools: null, error: '' },
];

function say(servers: McpServerState[]) {
  act(() => {
    useChatStore.getState().receive(TAB, { type: 'event', event: { kind: 'mcp', servers } });
  });
}

function draw() {
  const onClose = vi.fn();
  const rendered = renderWithProviders(<McpServers tabId={TAB} onClose={onClose} />);
  return { ...rendered, onClose };
}

describe('the MCP servers in the usage panel', () => {
  beforeEach(() => {
    vi.mocked(reconnectMcp).mockReset();
    vi.mocked(showChatPane).mockReset();
    useChatStore.getState().begin(TAB);
    useChatStore.getState().activate(TAB, '2.1.327', 'claude-opus-5-5', 'high');
  });

  it('waits for the plugin before it can be opened', async () => {
    draw();
    const toggle = await screen.findByRole('button', { name: /^MCP 伺服器/ });
    expect(toggle).toBeDisabled();
    expect(toggle).toHaveTextContent('讀取中…');
  });

  it('stays one line while every server is connected, and opens on request', async () => {
    say(CONNECTED);
    const { user } = draw();
    const toggle = await screen.findByRole('button', { name: /^MCP 伺服器/ });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    expect(toggle).toHaveTextContent('2 個已連線');
    expect(screen.queryByRole('list')).toBeNull();

    await user.click(toggle);
    const rows = within(screen.getByRole('list')).getAllByRole('listitem');
    expect(rows.map((row) => row.textContent)).toEqual([
      'cm-feedback內建已連線 1 個工具',
      'github使用者已連線 41 個工具',
    ]);
  });

  it('opens by itself with failures first, each with the CLI’s own words', async () => {
    say(TROUBLE);
    draw();
    const toggle = await screen.findByRole('button', { name: /^MCP 伺服器/ });
    expect(toggle).toHaveAttribute('aria-expanded', 'true');
    expect(toggle).toHaveAccessibleName(
      'MCP 伺服器：2 個已連線、2 個失敗、1 個需要驗證和1 個已停用',
    );
    const names = within(screen.getByRole('list'))
      .getAllByRole('listitem')
      .map((row) => row.querySelector('[title]')?.textContent);
    expect(names).toEqual(['docs-search', 'postgres', 'linear', 'cm-feedback', 'github', 'figma']);
    // The opening that repeats the row's name is left out; the rest is as the CLI said it.
    expect(
      screen.getByText('ECONNREFUSED: Unable to connect. Is the computer able to access the url?'),
    ).toBeInTheDocument();
    expect(screen.getByText('需要登入：在終端機執行 /mcp 完成驗證。')).toBeInTheDocument();
  });

  it('copies the whole error, and opens a long one on request', async () => {
    say(TROUBLE);
    const { user, connection } = draw();
    const copyText = vi.spyOn(connection.host, 'copyText').mockResolvedValue();
    const failed = (await screen.findAllByRole('listitem'))[1] as HTMLElement;
    expect(failed).toHaveTextContent('postgres');

    await user.click(within(failed).getByRole('button', { name: '複製錯誤' }));
    expect(copyText).toHaveBeenCalledWith(LONG);
    expect(within(failed).getByRole('button', { name: '已複製' })).toBeInTheDocument();

    const more = within(failed).getByRole('button', { name: '展開' });
    expect(more).toHaveAttribute('aria-expanded', 'false');
    await user.click(more);
    expect(within(failed).getByRole('button', { name: '收合' })).toHaveAttribute(
      'aria-expanded',
      'true',
    );
  });

  it('reconnects with the CLI’s own command and says what it answered', async () => {
    type Answer = Awaited<ReturnType<typeof reconnectMcp>>;
    let answer: (value: Answer) => void = () => {};
    vi.mocked(reconnectMcp).mockReturnValue(
      new Promise<Answer>((resolve) => {
        answer = resolve;
      }),
    );
    say(TROUBLE);
    const { user } = draw();
    const failed = (await screen.findAllByRole('listitem'))[0] as HTMLElement;

    await user.click(within(failed).getByRole('button', { name: '重新連線' }));
    expect(reconnectMcp).toHaveBeenCalledWith(TAB, 'docs-search');
    expect(within(failed).getByRole('button', { name: '正在重新連線…' })).toBeDisabled();

    await act(async () =>
      answer({
        kind: 'mcp_reconnect',
        requestId: 'c-1',
        server: 'docs-search',
        text: "Couldn't reconnect to docs-search",
      }),
    );
    expect(within(failed).getByRole('status')).toHaveTextContent(
      "Couldn't reconnect to docs-search",
    );
    expect(within(failed).getByRole('button', { name: '重新連線' })).toBeEnabled();
  });

  it('reconnects every server that failed at once, and says so while a turn runs', async () => {
    vi.mocked(reconnectMcp).mockReturnValue(new Promise(() => {}));
    say(TROUBLE);
    act(() => {
      useChatStore
        .getState()
        .receive(TAB, { type: 'event', event: { kind: 'turn_start', turn: 't1' } });
    });
    const { user } = draw();

    await user.click(await screen.findByRole('button', { name: '全部重新連線' }));
    expect(reconnectMcp).toHaveBeenCalledWith(TAB, 'all');
    expect(screen.getAllByRole('button', { name: '等回合結束後重新連線…' })).toHaveLength(3);
  });

  it('sends a sign-in to the terminal, and the person to the MCP settings', async () => {
    say(TROUBLE);
    const { user, onClose, router } = draw();

    await user.click(await screen.findByRole('button', { name: '開啟終端機' }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(showChatPane).toHaveBeenCalledWith(TAB, 'terminal');

    await user.click(screen.getByRole('button', { name: '管理 MCP 伺服器' }));
    expect(onClose).toHaveBeenCalledTimes(2);
    await waitFor(() => expect(router.state.location.pathname).toBe('/mcp'));
  });

  it('says so when the session has no server', async () => {
    say([]);
    const { user } = draw();
    const toggle = await screen.findByRole('button', { name: /^MCP 伺服器/ });
    expect(toggle).toHaveTextContent('沒有伺服器');
    await user.click(toggle);
    expect(screen.queryByRole('list')).toBeNull();
    expect(screen.getByRole('button', { name: '管理 MCP 伺服器' })).toBeInTheDocument();
  });
});
