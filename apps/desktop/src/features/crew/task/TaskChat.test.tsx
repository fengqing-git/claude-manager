import { act, screen, waitFor, within } from '@testing-library/react';
import { type ReactNode, useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { LinkAccountProvider } from '@/features/accounts/browser/webLinks';
import { ChatTranscript } from '@/features/claudeChat/ChatTranscript';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { FindRevealContext } from '@/features/claudeChat/find/findReveal';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { useTasksPanelStore } from '@/features/claudeChat/tasks/tasksPanelStore';
import { createDaemonChat } from '@/features/claudeChat/viewer/daemonState';
import { chatRef } from '@/features/claudeChat/viewer/fixtures/daemonLog';
import { INITIAL_VIEW } from '@/features/claudeChat/viewer/viewState';
import { DIGEST_HEADER } from '@/ipc/mock/crew/chatSamples';
import { markedAsPlugins } from '@/ipc/mock/pluginChats';
import { useInstanceById } from '@/ipc/queries';
import type { CrewTask } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TaskChat } from './TaskChat';
import { TaskMessage } from './TaskMessage';

const CHAT = 'crew-task-chat';

const TASK: CrewTask = {
  id: 't00001',
  goal: 'o1role',
  project: 'g1cmdv',
  title: '登入頁',
  member: 'm00001',
  memberName: '前端',
  worker: { account: 'work' },
  workerName: 'Work',
  state: 'done',
  next: 'member',
  workspace: 'own',
  input: { isLive: false, canContinue: true },
  createdAt: '2026-11-17T08:00:00Z',
  since: '2026-11-17T08:00:00Z',
};

/** The task while its member's program runs. */
const LIVE: CrewTask = {
  ...TASK,
  state: 'working',
  chat: { instance: 'work', session: '0192f7a0-0006-7000-8001-000000000005' },
};

const said = (id: string, text: string): ChatItem => ({ kind: 'user', id, text, images: [] });

/** A command that goes on in the background. */
const running = (id: string, title: string): BackgroundTask => ({
  id,
  kind: 'shell',
  title,
  detail: '',
  command: '',
  state: 'running',
  isBackground: true,
  startedAt: null,
  endedAt: null,
  cliId: id,
  steps: [],
  summary: '',
  result: '',
  isHandedBack: false,
  isCleared: false,
  model: null,
  effort: null,
  branch: null,
});

afterEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
  useTasksPanelStore.setState({ tabs: {} });
});

it('draws a member’s conversation as before: 駕駛員’s words, a plugin’s, and the person’s', async () => {
  showChat(CHAT, {
    items: [
      said('brief', '登入頁改版。做完跑測試並回報。'),
      { kind: 'assistant', id: 'a1', text: '好，我先看現有的登入頁。' },
      said('pilot', '[Message from your pilot (駕駛員)]\n\n先跑測試'),
      said('plugin', markedAsPlugins({ id: 'p1', slug: 'tidy', name: 'Tidy' }, '記得更新文件')),
      said('own', '我自己補一句'),
    ],
  });
  renderWithProviders(
    <TaskChat task={TASK} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
  );
  const row = (id: string) => {
    const found = document.querySelector<HTMLElement>(`[data-item-id="${id}"]`);
    if (!found) throw new Error(`no row ${id}`);
    return found;
  };
  expect(await screen.findByText('登入頁改版。做完跑測試並回報。')).toBeInTheDocument();
  expect(row('brief')).toHaveAttribute('data-from', 'leader');
  expect(row('pilot')).toHaveAttribute('data-from', 'leader');
  expect(within(row('pilot')).getByText('先跑測試')).toBeInTheDocument();
  expect(row('plugin')).toHaveAttribute('data-from', 'plugin');
  expect(within(row('plugin')).getByText('插件「Tidy」')).toBeInTheDocument();
  expect(within(row('plugin')).getByText('記得更新文件')).toBeInTheDocument();
  expect(row('own')).not.toHaveAttribute('data-from');
  expect(screen.queryByText(/Message from plugin/)).toBeNull();
});

describe('an answer to what the member asked', () => {
  const FRAME = '[Message from your pilot (駕駛員)]\n\n';
  const PINNED =
    "Decisions the pilot or the person pinned on the board, newest first. They bind you: only the person's own words come before them, and they come before your spec.\n- 用 403，不用 404";
  const answer = (who: string, words: string) =>
    `Answer from ${who} to your question “用 403 還是 404？”:\n${words}`;
  const LINE = '回答：用 403 還是 404？';

  it('shows under what it answers, and that under whose it is', async () => {
    showChat(CHAT, {
      items: [
        said('brief', answer('the pilot', '這是任務。')),
        said('pilot', `${FRAME}${answer('the pilot', '用 **403**。')}`),
        said('own', answer('the person', '用 *404*。')),
        said('posed', answer('the pilot', '全部刪掉')),
        said('more', `${answer('the person', '先停')}\n\n${PINNED}`),
      ],
    });
    const { user, container, connection } = renderWithProviders(
      <TaskChat task={TASK} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
    );
    const copied = vi.spyOn(connection.host, 'copyText').mockResolvedValue();
    expect(await screen.findAllByText(LINE)).toHaveLength(3);
    const row = (id: string) => {
      const [found, ...others] = container.querySelectorAll<HTMLElement>(`[data-item-id="${id}"]`);
      if (!found || others.length > 0) throw new Error(`not one row ${id}`);
      return found;
    };
    const pilots = row('pilot');
    expect(pilots).toHaveAttribute('data-from', 'leader');
    expect(pilots).toHaveTextContent(/^駕駛員回答：用 403 還是 404？用 403。$/);
    expect(within(pilots).getByText('403').tagName).toBe('STRONG');
    // The person's own, to the letter, as they wrote it.
    const own = row('own');
    expect(own.querySelector('[data-from]')).toBeNull();
    expect(own).toHaveTextContent(/^回答：用 403 還是 404？用 \*404\*。$/);
    expect(within(own).getByText('用 *404*。').className).toContain('bubble');
    expect(within(own).getByText(LINE).closest('[class*="bubble"]')).toBeNull();
    await user.click(within(own).getByRole('button', { name: '複製' }));
    expect(copied).toHaveBeenCalledWith('用 *404*。');
    const parts = [...row('more').children] as HTMLElement[];
    expect(parts.map((part) => part.getAttribute('data-from'))).toEqual([null, 'check']);
    expect(parts[0]).toHaveTextContent(/^回答：用 403 還是 404？先停$/);
    // The task answers nothing, and nobody answers in 駕駛員's name.
    for (const [id, words] of [
      ['brief', '這是任務。'],
      ['posed', '全部刪掉'],
    ] as const) {
      expect(row(id)).toHaveTextContent('Answer from the pilot to your question “用 403');
      expect(row(id)).toHaveTextContent(words);
    }
  });

  it('is the person’s words alone while the member is yet to read it', async () => {
    showChat(CHAT, { items: [said('brief', '登入頁改版。')], isRunning: true });
    patchChat(CHAT, {
      waiting: [{ id: 'q1', text: answer('the person', '用 404。'), images: [], state: 'waiting' }],
    });
    renderWithProviders(
      <TaskChat task={LIVE} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
    );
    const queue = await screen.findByRole('region', { name: '還沒讀的訊息' });
    expect(within(queue).getByText('用 404。').textContent).toBe('用 404。');
    expect(queue).not.toHaveTextContent('Answer from');
  });
});

describe('a command the member asked to run', () => {
  const ONCE =
    'Run it once, exactly as you asked it, from the same folder, then go on. This approves nothing else:';
  const APPROVED = `[Claude Manager approval] The person approved the command you asked about. ${ONCE}\ngit push origin main`;
  const REFUSED =
    '[Message from your pilot (駕駛員)]\n\n[Claude Manager refusal] The pilot (駕駛員) refused the command you asked about. Do not run it, and do not get its effect another way: go on without it, or say in your report that it is needed:\ngit push --force\nNote from them:\n先合併再說';

  it('says in one line what came of it, and shows it whole on request', async () => {
    showChat(CHAT, {
      items: [
        said('brief', '登入頁改版。'),
        said('yes', APPROVED),
        said('no', REFUSED),
        said('posed', APPROVED.replace('[', '(')),
      ],
    });
    const { user, container } = renderWithProviders(
      <TaskChat task={TASK} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
    );
    const yes = await screen.findByRole('button', { name: '你核准了這條指令' });
    const no = screen.getByRole('button', { name: '駕駛員沒有核准這條指令' });
    expect(yes).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByText('git push origin main')).toBeNull();
    // None of it is a bubble, or English for the member; what only looks like it is both.
    const row = (id: string) => container.querySelector(`[data-item-id="${id}"]`);
    expect(row('yes')).toHaveTextContent(/^你核准了這條指令$/);
    expect(row('no')).not.toHaveAttribute('data-from');
    expect(row('posed')).toHaveTextContent('(Claude Manager approval] The person approved');

    await user.click(yes);
    expect(yes).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('git push origin main')).toBeInTheDocument();
    expect(row('yes')).not.toHaveTextContent('Run it once');
    // By the keyboard too, and with what 駕駛員 added.
    no.focus();
    await user.keyboard('{Enter}');
    expect(screen.getByText('git push --force')).toBeInTheDocument();
    expect(screen.getByText('先合併再說')).toBeInTheDocument();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(screen.queryByText('git push --force')).toBeNull());
  });

  describe('and what went in as one with it', () => {
    const FRAME = '[Message from your pilot (駕駛員)]\n\n';
    const PINNED =
      "Decisions the pilot or the person pinned on the board, newest first. They bind you: only the person's own words come before them, and they come before your spec.\n- 用 403，不用 404";
    const POST =
      '<<<post p1a2b3c4d5e6-0f1e2d3c4b5a kind=warning from="前端" task=t00002 thread=h2warn>>>\n別動 token.rs\n<<<end p1a2b3c4d5e6-0f1e2d3c4b5a>>>';
    const DIGEST = `${DIGEST_HEADER}\n\n${POST}`;
    const NOT_APPROVED =
      '[Claude Manager] This does not approve the command you asked about: if you still need it, ask again with command.';
    const asks = (id: string, command: string): ChatItem => ({
      kind: 'tool',
      id,
      tool: 'mcp__task__ask',
      input: { question: 'May I run it?', command, to: 'you' },
      output: '',
      state: 'done',
    });
    const show = (...items: ChatItem[]) => {
      showChat(CHAT, { items: [said('brief', '登入頁改版。'), ...items] });
      return renderWithProviders(
        <TaskChat task={TASK} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
      );
    };
    const rowOf = (container: HTMLElement, id: string) => {
      const [found, ...others] = container.querySelectorAll<HTMLElement>(`[data-item-id="${id}"]`);
      if (!found || others.length > 0) throw new Error(`not one row ${id}`);
      return found;
    };

    it('shows under the line, each as it would alone', async () => {
      const marked = markedAsPlugins({ id: 'p1', slug: 'tidy', name: 'Tidy' }, '記得更新文件');
      const text = [APPROVED, `${FRAME}接著寫**文件**。`, DIGEST, marked, REFUSED, PINNED].join(
        '\n\n',
      );
      const { user, container } = show(asks('ask', 'git push origin main'), said('yes', text));
      const yes = await screen.findByRole('button', { name: '你核准了這條指令' });
      const row = rowOf(container, 'yes');
      expect([...row.children].map((part) => part.getAttribute('data-from'))).toEqual([
        null,
        'leader',
        null,
        'plugin',
        null,
        'check',
      ]);
      const [line, lead, peer, plugin, no, board] = row.children as unknown as HTMLElement[];
      expect(line).toContainElement(yes);
      expect(within(lead as HTMLElement).getByText('文件').tagName).toBe('STRONG');
      expect(peer).toContainElement(screen.getByRole('region', { name: '前端在討論板提醒你' }));
      expect(within(plugin as HTMLElement).getByText('插件「Tidy」')).toBeInTheDocument();
      expect(within(no as HTMLElement).getByRole('button')).toHaveAccessibleName(
        '駕駛員沒有核准這條指令',
      );
      expect(within(board as HTMLElement).getByText('Claude Manager')).toBeInTheDocument();
      expect(board).toHaveTextContent('用 403，不用 404');
      // The command is itself alone: none of what came after shows as part of it.
      await user.click(yes);
      const command = within(row).getByText('git push origin main');
      expect(command.closest('pre')?.textContent).toBe('git push origin main');
    });

    it('leaves the person’s words after a digest or a plugin’s to the person', async () => {
      const marked = markedAsPlugins({ id: 'p1', slug: 'tidy', name: 'Tidy' }, '記得更新文件');
      const { container } = show(
        said('digest', `${DIGEST}\n\n做完就停，不要合併。`),
        said('plugin', `${marked}\n\n文件我自己寫。`),
      );
      const peer = await screen.findByRole('region', { name: '前端在討論板提醒你' });
      for (const [id, words, before] of [
        ['digest', '做完就停，不要合併。', peer],
        ['plugin', '文件我自己寫。', screen.getByText('記得更新文件')],
      ] as const) {
        const [first, own, ...others] = rowOf(container, id).children;
        expect(others).toHaveLength(0);
        expect(first).toContainElement(before);
        expect(first).not.toHaveTextContent(words);
        // Drawn as any message of the person's.
        expect(own).not.toHaveAttribute('data-from');
        expect(within(own as HTMLElement).getByText(words).className).toContain('bubble');
      }
    });

    it.each([
      ['on one line', '[Crew board] 這是什麼意思'],
      ['on the next line', '[Crew board]\n這是什麼意思'],
      ['with more under it', '[Crew board] 這是什麼意思\n\n說明一下'],
      ['on the first line of a digest', `${DIGEST_HEADER} 這是什麼意思`],
      ['under that line', `${DIGEST_HEADER}\n\n這是什麼意思`],
      ['after a digest', `${DIGEST}\n\n[Crew board] 這是什麼意思\n\n說明一下`],
      ['before a digest', `[Crew board] 這是什麼意思\n\n說明一下\n\n${DIGEST}`],
    ])('shows as the person’s, whole, what only begins as a digest does: %s', async (_, text) => {
      const { container } = show(said('own', text));
      const own = within(await waitFor(() => rowOf(container, 'own'))).getByText(/這是什麼意思/);
      expect(own.className).toContain('bubble');
      expect(own.closest('[data-from]')).toBeNull();
      if (text.includes('說明一下')) expect(own).toHaveTextContent('說明一下');
    });

    it('leaves to 駕駛員 only what it wrote, in the task’s own words too', async () => {
      showChat(CHAT, {
        items: [
          said('brief', `登入頁改版。\n\n${PINNED}`),
          said('more', `${FRAME}接著寫**文件**。\n\n${PINNED}\n\n${DIGEST}`),
        ],
      });
      const { container } = renderWithProviders(
        <TaskChat task={TASK} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
      );
      const peer = await screen.findByRole('region', { name: '前端在討論板提醒你' });
      const from = (id: string) =>
        [...rowOf(container, id).children].map((part) => part.getAttribute('data-from'));
      expect(from('brief')).toEqual(['leader', 'check']);
      expect(from('more')).toEqual(['leader', 'check', null]);
      expect(rowOf(container, 'more').children[2]).toContainElement(peer);
      for (const id of ['brief', 'more']) {
        const [lead, board] = rowOf(container, id).children;
        expect(lead).not.toHaveTextContent('用 403，不用 404');
        expect(board).toHaveTextContent('用 403，不用 404');
      }
      expect(screen.getByText('文件').tagName).toBe('STRONG');
    });

    it('leaves to the person only what they wrote, to a member that goes on with it', async () => {
      const { user, container, connection } = show(
        said('own', `先停，*全部* 用 403\n\n${PINNED}\n\n${DIGEST}`),
      );
      const copied = vi.spyOn(connection.host, 'copyText').mockResolvedValue();
      const peer = await screen.findByRole('region', { name: '前端在討論板提醒你' });
      const parts = [...rowOf(container, 'own').children] as HTMLElement[];
      expect(parts.map((part) => part.getAttribute('data-from'))).toEqual([null, 'check', null]);
      const [own, board, digest] = parts as [HTMLElement, HTMLElement, HTMLElement];
      const words = within(own).getByText('先停，*全部* 用 403');
      expect(words.className).toContain('bubble');
      expect(words.textContent).toBe('先停，*全部* 用 403');
      expect(within(board).getByText('Claude Manager')).toBeInTheDocument();
      expect(board).toHaveTextContent('用 403，不用 404');
      expect(digest).toContainElement(peer);
      await user.click(within(own).getByRole('button', { name: '複製' }));
      expect(copied).toHaveBeenCalledWith('先停，*全部* 用 403');
    });

    it('leaves to whoever wrote them words that approve no command, without the daemon’s', async () => {
      const marked = markedAsPlugins({ id: 'p1', slug: 'tidy', name: 'Tidy' }, '記得更新文件');
      const { user, container, connection } = show(
        said('own', `先看 log\n\n${NOT_APPROVED}`),
        said('plugin', `${marked}\n\n${NOT_APPROVED}`),
      );
      const copied = vi.spyOn(connection.host, 'copyText').mockResolvedValue();
      await screen.findByText('先看 log');
      const partsOf = (id: string) => [...rowOf(container, id).children] as HTMLElement[];
      const from = (id: string) => partsOf(id).map((part) => part.getAttribute('data-from'));
      expect(from('own')).toEqual([null, 'check']);
      // Nothing of the person's is there: they wrote none of it.
      expect(from('plugin')).toEqual(['plugin', 'check']);
      for (const id of ['own', 'plugin']) {
        const [words, added] = partsOf(id) as [HTMLElement, HTMLElement];
        expect(words).not.toHaveTextContent('This does not approve');
        expect(within(added).getByText('Claude Manager')).toBeInTheDocument();
        expect(within(added).getByText(NOT_APPROVED)).toBeInTheDocument();
      }
      const [own] = partsOf('own') as [HTMLElement];
      await user.click(within(own).getByRole('button', { name: '複製' }));
      expect(copied).toHaveBeenCalledWith('先看 log');
    });

    it('leaves to the person a picture they sent without words', async () => {
      const picture = { kind: 'user', id: 'pic', text: PINNED, images: ['blob:shot'] } as const;
      const { container } = show(picture, said('gone', PINNED));
      await screen.findAllByText('Claude Manager');
      const [own, board, ...others] = [...rowOf(container, 'pic').children] as HTMLElement[];
      expect(others).toHaveLength(0);
      expect(own?.querySelectorAll('img')).toHaveLength(1);
      expect(own?.textContent).toBe('');
      expect(board).toHaveAttribute('data-from', 'check');
      expect(board?.querySelector('img')).toBeNull();
      // Where the record does not say there was one, nothing is there of theirs.
      const [only, ...more] = rowOf(container, 'gone').children;
      expect(more).toHaveLength(0);
      expect(only).toHaveAttribute('data-from', 'check');
    });

    it('shows the person’s pictures once, with the first of their messages', async () => {
      const text = [DIGEST, APPROVED, '先看圖', PINNED, '再改'].join('\n\n');
      const row = { kind: 'user', id: 'both', text, images: ['blob:shot'] } as const;
      const { container } = show(asks('ask', 'git push origin main'), row);
      const bubble = async (words: string) =>
        (await screen.findByText(words)).closest('[class*="user"]') as HTMLElement;
      expect((await bubble('先看圖')).querySelectorAll('img')).toHaveLength(1);
      expect((await bubble('再改')).querySelector('img')).toBeNull();
      expect(rowOf(container, 'both').querySelectorAll('img')).toHaveLength(1);
    });

    it('is not under the person’s words while the member is yet to read them', async () => {
      const picture = { id: 'p1', ext: 'png', preview: 'blob:shot', file: new Blob() };
      showChat(CHAT, { items: [said('brief', '登入頁改版。')], isRunning: true });
      patchChat(CHAT, {
        waiting: [
          { id: 'q1', text: `先停\n\n${PINNED}`, images: [], state: 'waiting' },
          { id: 'q2', text: PINNED, images: [picture], state: 'waiting' },
        ],
      });
      renderWithProviders(
        <TaskChat task={LIVE} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
      );
      const queue = await screen.findByRole('region', { name: '還沒讀的訊息' });
      expect(within(queue).getByText('先停').textContent).toBe('先停');
      expect(within(queue).getByText('1 張相片')).toBeInTheDocument();
      expect(queue).not.toHaveTextContent(/Decisions the pilot|用 403/);
    });

    it('leaves the person’s next words the person’s, by the command the member asked about', async () => {
      const text = `${APPROVED}\n\n做完就停，不要合併。`;
      const { container } = show(asks('ask', 'git push origin main'), said('yes', text));
      expect(await screen.findByRole('button', { name: '你核准了這條指令' })).toBeInTheDocument();
      expect(screen.getByText('做完就停，不要合併。')).toBeInTheDocument();
      expect(rowOf(container, 'yes').querySelector('[data-from]')).toBeNull();
    });

    it('is not told apart by guessing: the row shows whole, and nothing in it is folded', async () => {
      const own = `${APPROVED}\n\n做完就停，不要合併。`;
      const pilots = `${APPROVED.replace('The person', 'The pilot (駕駛員)')}\n\n# 也 *別* 刪`;
      const { container } = show(said('yes', own), said('its', `${FRAME}${pilots}`));
      await screen.findByText(/The person approved/);
      expect(screen.queryByRole('button', { name: /核准了這條指令/ })).toBeNull();
      expect(rowOf(container, 'yes').textContent).toContain(own);
      expect(rowOf(container, 'its')).toHaveAttribute('data-from', 'leader');
      expect(rowOf(container, 'its').textContent).toContain(pilots);
    });

    it('is told once the call that asked is there, read from further up', async () => {
      const text = `${APPROVED}\n\n做完就停，不要合併。`;
      showChat(CHAT, { items: [said('note', '先看'), said('yes', text)] });
      // There is more above, before and after.
      const watched = createDaemonChat(chatRef(), INITIAL_VIEW);
      const viewer = { ...watched.viewer, earlier: 'p1' };
      useChatStore.setState({ viewers: { [CHAT]: { ...watched, viewer } } });
      renderWithProviders(
        <TaskChat task={TASK} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
      );
      expect(await screen.findByText(/The person approved/)).toBeInTheDocument();
      const items = useChatStore.getState().chats[CHAT]?.items ?? [];
      act(() => patchChat(CHAT, { items: [asks('ask', 'git push origin main'), ...items] }));
      expect(await screen.findByRole('button', { name: '你核准了這條指令' })).toBeInTheDocument();
      expect(screen.queryByText(/The person approved/)).toBeNull();
      expect(screen.getByText('做完就停，不要合併。')).toBeInTheDocument();
    });

    it('opens where a find lands in it, the command with it', async () => {
      const row = { kind: 'user', id: 'yes', text: '', images: [] } as const;
      renderWithProviders(
        <FindRevealContext value={{ itemId: 'yes', serial: 1 }}>
          <TaskMessage
            row={row}
            said={{
              kind: 'decided',
              decided: { said: 'youApproved', command: 'git push', holds: null, note: null },
              after: [{ kind: 'own', text: '做完就停。' }],
            }}
            chatKey={CHAT}
            name="Work"
            project="g1cmdv"
          />
        </FindRevealContext>,
      );
      expect(await screen.findByText('git push')).toBeInTheDocument();
    });
  });

  it('is the same line while the member is yet to read it', async () => {
    showChat(CHAT, { items: [said('brief', '登入頁改版。')], isRunning: true });
    patchChat(CHAT, {
      waiting: [{ id: 'q1', text: APPROVED, images: [], state: 'waiting' }],
    });
    renderWithProviders(
      <TaskChat task={LIVE} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
    );
    const queue = await screen.findByRole('region', { name: '還沒讀的訊息' });
    expect(within(queue).getByText('你核准了這條指令')).toBeInTheDocument();
    expect(queue).not.toHaveTextContent('The person approved');
  });

  it('stays the words it is as the first of the conversation, and in any other one', async () => {
    showChat(CHAT, { items: [said('brief', APPROVED)] });
    const { unmount } = renderWithProviders(
      <TaskChat task={TASK} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
    );
    expect(await screen.findByText(/The person approved/)).toBeInTheDocument();
    expect(screen.queryByText('你核准了這條指令')).toBeNull();
    unmount();
    showChat(CHAT, { items: [said('first', 'Hello'), said('yes', APPROVED)] });
    renderWithProviders(
      <ChatTranscript
        tabId={CHAT}
        isRunning={false}
        isAwaiting={false}
        onShowTerminal={() => {}}
      />,
      { route: '/chat', path: '/chat' },
    );
    expect(await screen.findByText(/The person approved/)).toBeInTheDocument();
    expect(screen.queryByText('你核准了這條指令')).toBeNull();
  });
});

it('says how many background tasks a member who finished its turn waits for', async () => {
  const tasks = [running('dev', '開發伺服器')];
  showChat(CHAT, { items: [said('own', '測試放到背景跑')], isRunning: true, tasks });
  renderWithProviders(
    <TaskChat task={LIVE} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
  );
  expect(await screen.findByRole('status')).toHaveTextContent('思考中');
  expect(screen.queryByText(/在等/)).toBeNull();
  act(() => patchChat(CHAT, { isRunning: false }));
  expect(screen.getByRole('status')).toHaveTextContent('在等 1 個背景任務');
  act(() => patchChat(CHAT, { tasks: [] }));
  expect(screen.queryByText(/在等/)).toBeNull();
});

describe('a member’s background tasks', () => {
  const WAITS = '在等 1 個背景任務';
  const panel = () => screen.getByRole('complementary', { name: '背景任務' });

  it('open over its conversation from the line that waits for them, and give the box the keyboard after', async () => {
    const onFocusBox = vi.fn();
    showChat(CHAT, {
      items: [said('own', '測試放到背景跑')],
      tasks: [running('dev', '開發伺服器')],
    });
    const { user } = renderWithProviders(
      <TaskChat task={LIVE} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={onFocusBox} />,
    );
    await user.click(await screen.findByRole('button', { name: WAITS }));
    expect(panel().closest('[inert]')).toBeNull();
    expect(within(panel()).getByText('開發伺服器')).toBeInTheDocument();
    await waitFor(() =>
      expect(within(panel()).getByRole('heading', { name: '背景任務' })).toHaveFocus(),
    );
    // Taking all of the conversation, it leaves none of it to the keyboard behind it.
    const log = screen.getByRole('log');
    expect(log.closest('[inert]')).toBeNull();
    await user.click(within(panel()).getByRole('button', { name: '放大' }));
    expect(log.closest('[inert]')).not.toBeNull();
    await user.keyboard('{Escape}');
    expect(panel().closest('[inert]')).not.toBeNull();
    expect(log.closest('[inert]')).toBeNull();
    expect(onFocusBox).toHaveBeenCalledOnce();
  });

  it('open at the one a row of the conversation started, also once the conversation is over', async () => {
    const start: ChatItem = {
      kind: 'tool',
      id: 'dev',
      tool: 'Bash',
      input: { command: 'pnpm dev', run_in_background: true },
      state: 'done',
      output: '',
      isTask: true,
    };
    showChat(CHAT, {
      items: [said('own', '把開發伺服器放到背景跑'), start],
      tasks: [{ ...running('dev', '開發伺服器'), state: 'stopped' }],
    });
    const { user } = renderWithProviders(
      <TaskChat task={TASK} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
    );
    await user.click(await screen.findByRole('button', { name: /^背景指令：開發伺服器/ }));
    expect(panel().closest('[inert]')).toBeNull();
    const row = within(panel()).getByRole('button', { name: /^開發伺服器已停止/ });
    expect(row).toHaveAttribute('aria-expanded', 'true');
    await waitFor(() => expect(row).toHaveFocus());
  });

  it('are closed where the task shows next, and when it is opened again', async () => {
    let showIn: (places: readonly string[]) => void = () => {};
    function Places() {
      const [places, setPlaces] = useState<readonly string[]>(['side']);
      showIn = setPlaces;
      return places.map((place) => (
        <section key={place} aria-label={place}>
          <TaskChat task={LIVE} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />
        </section>
      ));
    }
    showChat(CHAT, {
      items: [said('own', '測試放到背景跑')],
      tasks: [running('dev', '開發伺服器')],
    });
    const { user } = renderWithProviders(<Places />);
    await user.click(await screen.findByRole('button', { name: WAITS }));
    // Moved to the middle, its copy at the side stays a moment as it was.
    act(() => showIn(['side', 'middle']));
    const middle = screen.getByRole('region', { name: 'middle' });
    expect(within(middle).queryByRole('complementary', { name: '背景任務' })).toBeNull();
    act(() => showIn(['middle']));
    expect(panel().closest('[inert]')).not.toBeNull();
    await user.click(within(middle).getByRole('button', { name: WAITS }));
    expect(panel().closest('[inert]')).toBeNull();
    act(() => showIn([]));
    act(() => showIn(['side']));
    expect(panel().closest('[inert]')).not.toBeNull();
  });
});

describe('a file a member names', () => {
  const ACCOUNT = sampleInstance('work').instance.id;
  const FOLDER = '/Users/me/Developer/app';
  const WORKTREE = `${FOLDER}/.claude/worktrees/cm-t00001`;

  /** Drawn once the account is known: a file opens on its behalf. */
  function Known({ children }: { children: ReactNode }) {
    return useInstanceById(ACCOUNT) ? children : null;
  }

  it.each([
    ['its own work folder', { ...LIVE, worktree: WORKTREE }, WORKTREE],
    ['the goal’s folder without one', LIVE, FOLDER],
  ])('opens from %s, as its account sees it', async (_name, task, from) => {
    showChat(CHAT, {
      items: [{ kind: 'assistant', id: 'a1', text: '改了 `src/login.ts:42`。' }],
    });
    const { user, connection } = renderWithProviders(
      <LinkAccountProvider value={ACCOUNT}>
        <Known>
          <TaskChat
            task={task}
            folder={FOLDER}
            chatKey={CHAT}
            onShowTerminal={() => {}}
            onFocusBox={() => {}}
          />
        </Known>
      </LinkAccountProvider>,
    );
    const openInEditor = vi.spyOn(connection.host, 'openInEditor').mockResolvedValue();
    await user.click(await screen.findByRole('button', { name: /login\.ts/ }));
    expect(openInEditor.mock.calls).toEqual([[ACCOUNT, `${from}/src/login.ts`, 42]]);
  });
});
