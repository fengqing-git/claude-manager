// A switch of sub-sessions as the conversation shows it: a line of its own, told by what came of
// it, that opens to what came of each.
import { act, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { i18n } from '@/i18n';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ToolItem } from '../chatModel';
import { showChat } from '../chatTestKit';
import { ToolRow } from '../ToolGroup';
import { toolTitle } from '../toolActivity';
import { RowView } from '../transcript/RowView';
import { groupRows } from '../transcript/rows';
import { useSubSessionStore } from './subSessionStore';
import { SWITCH_TOOL } from './switchCall';

const SESSION = '7c9e6679-7425-40de-944b-e07fc1f90ae7';
const OTHER = '0f8fad5b-d9cb-469f-a165-70867728950e';
const INPUT = { sessions: [SESSION, OTHER], model: 'opus', effort: 'xhigh', person_asked: true };
const FAST =
  'model Opus 5.6: not switched, fast mode is on there and this model has none; ' +
  'effort xhigh: not switched, as the model was not';

const answer = (...lines: string[]) =>
  `${lines.join('\n')}\n\nThe ones that wait switch once their turn ends.`;
const line = (said: string, title = 'Docs', id = SESSION) => `- ${id}: "${title}" — ${said}`;
const DOCS = line('model Opus 5.6: switched; effort xhigh: switched');
const CI = line('working; model Opus 5.6: waits; effort xhigh: waits', 'CI', OTHER);

let serial = 0;
function call(patch: Partial<ToolItem> = {}): ToolItem {
  serial += 1;
  const base = { kind: 'tool', id: `c${serial}`, tool: SWITCH_TOOL, input: INPUT } as const;
  return { ...base, state: 'done', output: answer(DOCS, CI), ...patch };
}

const terminal = () => useTerminalStore.getState();
let parent = '';

/** The row these calls next to each other make, as the transcript draws it. */
function draw(...calls: ToolItem[]) {
  const [row] = groupRows(calls);
  if (!row) throw new Error('no row');
  return renderWithProviders(
    <RowView
      tabId={parent}
      row={row}
      isStreaming={false}
      openLink={vi.fn()}
      openPath={vi.fn()}
      copy={vi.fn()}
      onShowTerminal={vi.fn()}
    />,
  );
}

/** Opens the one line there is and gives what stands under it. */
async function opened(item: ToolItem) {
  const { user, container } = draw(item);
  const [head] = await screen.findAllByRole('button');
  if (!head) throw new Error('no line');
  await user.click(head);
  const panel = document.getElementById(head.getAttribute('aria-controls') ?? '');
  if (!panel) throw new Error('nothing opened');
  // What the tool is called and what it was given are for Claude, whatever became of the call.
  expect(container).not.toHaveTextContent(/set_session_model|mcp__|person_asked|sessions:|\{/);
  return { user, head, panel };
}

beforeEach(() => {
  parent = terminal().openTab(1, 'claude', '/Users/me/app', { chat: true });
});

afterEach(() => {
  terminal().closeAll();
  useSubSessionStore.setState({ links: {}, titles: {}, adopting: {} });
});

describe('the line of a switch in the conversation', () => {
  it('stands on its own, between other calls and beside another switch', async () => {
    const read = (id: string): ToolItem => ({
      ...{ kind: 'tool', id, tool: 'Read', input: { file_path: `/w/${id}.ts` } },
      ...{ state: 'done', output: '' },
    });
    draw(read('a'), call(), call({ output: answer(DOCS) }), read('b'));
    const lines = await screen.findAllByRole('button');
    expect(lines.map((each) => each.textContent)).toEqual([
      '讀取了 a.ts',
      '把 2 段子對話中的 1 段換成 Opus 5.6 · Extra，1 段等這一輪做完',
      '把 1 段子對話換成 Opus 5.6 · Extra',
      '讀取了 b.ts',
    ]);
  });

  it('ends in a check mark only where nothing was left as it was', async () => {
    const ends = async (...lines: string[]) => {
      const { unmount } = draw(call({ output: answer(...lines) }));
      const { textContent } = (await screen.findByRole('button')).closest('div') ?? {};
      unmount();
      return textContent;
    };
    expect(await ends(DOCS)).toMatch(/Extra成功$/);
    expect(await ends(DOCS, CI)).toMatch(/1 段等這一輪做完成功$/);
    expect(await ends(DOCS, line(FAST))).toMatch(/1 段沒換成$/);
    expect(await ends(line(FAST), line(FAST))).toMatch(
      /^2 段子對話沒換成 Opus 5\.6 · Extra那邊開著快速模式，這個模型沒有失敗$/,
    );
  });

  it('is read out whole, and tells a pointer the whole of what is cut short', async () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(80);
    vi.spyOn(HTMLElement.prototype, 'scrollWidth', 'get').mockReturnValue(300);
    const { user } = draw(call());
    const head = await screen.findByRole('button');
    const whole = '把 2 段子對話中的 1 段換成 Opus 5.6 · Extra，1 段等這一輪做完';
    expect(head.getAttribute('aria-labelledby')?.split(' ')).toHaveLength(4);
    expect(head).toHaveAccessibleName(/^把 2 段子對話中的 1 段換成 .*Extra\s*，1 段等這一輪做完/);
    await user.hover(head);
    expect(head).toHaveAttribute('title', whole);
    vi.restoreAllMocks();
  });

  it('names the model by the conversation’s own list until the answer does', async () => {
    showChat(parent, {});
    draw(call({ state: 'running', output: '' }));
    expect(await screen.findByText('正在把 2 段子對話換成 Opus 5.5 · Extra')).toBeInTheDocument();
  });
});

describe('what a switch opens to', () => {
  it('lists each sub-session with what came of it, and why', async () => {
    const lines = [
      DOCS,
      CI,
      line('model Opus 5.6: already so; effort xhigh: already so', 'A "quoted" — title'),
      line(
        'model Haiku 5.5: switched; effort xhigh: not switched, this model does not take it',
        'Small',
      ),
      line(FAST, 'Fast'),
      line('model Opus 5.6: not switched, Claude Code said "404; model: gone"', 'Refused'),
      line('not open', ''),
    ];
    const { head, panel } = await opened(call({ output: answer(...lines) }));
    const list = within(panel).getByRole('list');
    expect(list).toHaveAttribute('aria-labelledby', head.id);
    const rows = within(list).getAllByRole('listitem');
    expect(rows.map((row) => [...row.children].slice(1).map((part) => part.textContent))).toEqual([
      ['Docs', '換好了'],
      ['CI', '這一輪做完再換'],
      ['A "quoted" — title', '本來就是'],
      ['Small', '模型換好了，思考強度沒換 · 這個模型沒有這一檔思考強度'],
      ['Fast', '沒換成 · 那邊開著快速模式，這個模型沒有'],
      ['Refused', '沒換成 · Claude Code 說：404; model: gone'],
      ['未命名的子對話', '沒開著'],
    ]);
    expect(panel).not.toHaveTextContent('The ones that wait');
    // None has an open tab: there is nowhere to go.
    expect(within(list).queryByRole('button')).toBeNull();
  });

  it('leads to a sub-session while its tab is open', async () => {
    const child = terminal().openTab(1, 'claude', '/Users/me/app', {
      chat: true,
      parent,
      isBackground: true,
      resume: SESSION,
    });
    const { user, panel } = await opened(call());
    expect(within(panel).getAllByRole('button')).toHaveLength(1);
    await user.click(within(panel).getByRole('button', { name: '開啟子對話 Docs' }));
    expect(terminal().active[1]).toBe(child);
    act(() => terminal().closeTab(child));
    expect(within(panel).queryByRole('button')).toBeNull();
    expect(within(panel).getByText('Docs')).toBeInTheDocument();
  });

  it('says what is to come while it runs', async () => {
    const { panel } = await opened(call({ state: 'running', output: '' }));
    expect(panel).toHaveTextContent(/^結果出來後會列在這裡$/);
  });

  it('says that nobody knows what came of one that was stopped', async () => {
    const { panel } = await opened(call({ state: 'stopped', output: '' }));
    expect(panel).toHaveTextContent(/^沒等到結果，有幾段可能已經換了$/);
  });

  it('says that those asked still switch where the turn was stopped, and does not call it failed', async () => {
    const output =
      'The turn was stopped before every sub-session had answered: those that were asked switch ' +
      'all the same. list_sessions shows how it went.';
    const { head, panel } = await opened(call({ state: 'error', output }));
    expect(panel).toHaveTextContent(/^這一輪停下時還沒等到全部回答，已經問到的會照樣換$/);
    expect(within(panel).queryByRole('alert')).toBeNull();
    const line = head.closest('div');
    expect(line).toHaveTextContent(/^要求把 2 段子對話換成 .*照樣換已停止$/);
    expect(line).not.toHaveTextContent(/失敗|The turn/);
  });

  it('says why nothing was switched, in the person’s language', async () => {
    const output =
      'Not switched: the person did not ask for it in the message this turn began with. Ask them.';
    const { panel } = await opened(call({ state: 'error', output }));
    expect(within(panel).getByRole('alert')).toHaveTextContent(
      /^你傳訊息說要換時才會換。想換的話，跟 Claude 說一聲就好$/,
    );
    expect(panel).not.toHaveTextContent('Not switched');
  });

  it('shows an answer in another form as it is', async () => {
    const { panel } = await opened(call({ output: 'Switched two of them.\nOne is busy.' }));
    expect(within(panel).queryByRole('list')).toBeNull();
    expect(panel).toHaveTextContent(/^Switched two of them\.\s*One is busy\.$/);
  });

  it('shows an error it has no words for as it is', async () => {
    const { panel } = await opened(call({ state: 'error', output: 'Claude Manager is closing.' }));
    expect(within(panel).getByRole('alert')).toHaveTextContent('Claude Manager is closing.');
  });

  it('opens to the same among the steps of an agent', async () => {
    const step = call();
    const title = toolTitle(step, false, i18n.getFixedT('zh-TW'));
    const { user, container } = renderWithProviders(
      <ToolRow item={step} title={title} isCompact />,
    );
    await user.click(
      await screen.findByRole('button', {
        name: /^把 2 段子對話中的 1 段換成 .*，1 段等這一輪做完$/,
      }),
    );
    expect(screen.getAllByRole('listitem')).toHaveLength(2);
    expect(container).not.toHaveTextContent(/set_session_model|person_asked/);
  });
});
