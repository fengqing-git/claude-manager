import { screen } from '@testing-library/react';
import { Tree } from 'react-aria-components';
import { afterEach, describe, expect, it } from 'vitest';
import { INITIAL_CHAT, type ToolItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatTaskItem, ChatTasksMoreItem } from './ChatTaskItem';
import type { ChatTaskRef } from './chatTaskRows';
import type { ChatTaskNode, ConversationNode } from './sidebarTree';
import { chatKey, useRunningTasksStore } from './useDaemonRunningTasks';

const ACCOUNT = '0194e3a0-0000-7000-8000-000000000001';
const SESSION = '00000000-0000-4000-8000-000000000001';
const TAB = 't1';

const holder: ConversationNode = {
  kind: 'conversation',
  key: SESSION,
  session: SESSION,
  tab: null,
  indexed: null,
  project: 'app',
  projectPath: '/app',
  isLinuxOnly: false,
  children: [],
};

const ref: ChatTaskRef = {
  id: 'c1',
  cliId: 'a1',
  parent: null,
  title: '讀解析器',
  startedAt: null,
};

function node(source: ChatTaskNode['source'], parentTitle: string | null = null): ChatTaskNode {
  return {
    kind: 'chatTask',
    key: `chatTask:${SESSION}:c1`,
    holder,
    source,
    task: ref,
    parentTitle,
    children: [],
  };
}

function running(startedAt: number): BackgroundTask {
  return {
    id: 'c1',
    kind: 'agent',
    title: '讀解析器',
    detail: 'Explore',
    command: '',
    state: 'running',
    isBackground: true,
    startedAt,
    endedAt: null,
    cliId: 'a1',
    steps: [
      {
        id: 's1',
        tool: 'Read',
        input: { file_path: '/src/parse.rs' },
        state: 'running',
        output: '',
      },
    ],
    summary: '',
    result: '',
    isHandedBack: false,
    isCleared: false,
    model: 'claude-haiku-5',
    effort: null,
    branch: null,
  };
}

function show(shown: ChatTaskNode) {
  return renderWithProviders(
    <Tree aria-label="tasks">
      <ChatTaskItem
        node={shown}
        account={ACCOUNT}
        color="blue"
        stagger={0}
        query=""
        isOpen={false}
      />
    </Tree>,
  );
}

afterEach(() => {
  useChatStore.setState({ chats: {} });
  useRunningTasksStore.setState({ chats: {} });
});

describe('a running task’s row in the sidebar', () => {
  it('names it, the model, how long it has run and what it does now, from its tab', async () => {
    const tasks = [running(Date.now() - 125_000)];
    useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', tasks } } });
    show(node({ kind: 'tab', tab: TAB }, '規劃'));
    const row = await screen.findByRole('row');
    expect(row).toHaveAccessibleName(
      '子代理「讀解析器」，Explore，模型：Haiku 5，已執行 2 分鐘，目前：正在讀取 parse.rs，由「規劃」啟動',
    );
    expect(screen.getByText('讀解析器')).toBeVisible();
    expect(screen.getByText('正在讀取 parse.rs')).toBeVisible();
    expect(screen.getByText('Haiku 5')).toBeVisible();
    expect(screen.getByText('2 分鐘')).toBeVisible();
  });

  it('is told as a command, by its name, where one on the computer went on in the background', async () => {
    const task: BackgroundTask = {
      ...running(Date.now() - 125_000),
      kind: 'other',
      title: 'export CI=1',
      detail: 'MCP task',
      cliId: 'k1',
      steps: [],
      model: null,
    };
    const call: ToolItem = {
      kind: 'tool',
      id: 'c9',
      tool: 'mcp__host__run',
      input: { command: 'export CI=1\ncd /w/app && cargo test --workspace' },
      state: 'done',
      output: 'MCP tool "host/run" was moved to the background as task k1.',
    };
    const chat = { ...INITIAL_CHAT, phase: 'active', tasks: [task], items: [call] } as const;
    useChatStore.setState({ chats: { [TAB]: chat } });
    show(node({ kind: 'tab', tab: TAB }));
    const row = await screen.findByRole('row');
    expect(row).toHaveAccessibleName('背景指令「cargo test」，已執行 2 分鐘');
    expect(row).toHaveAttribute('data-kind', 'shell');
    expect(screen.getByText('cargo test')).toBeVisible();
  });

  it('reads one the daemon runs from the daemon’s word, and shows seconds in steps of five', async () => {
    const startedAt = new Date(Date.now() - 23_000).toISOString();
    useRunningTasksStore.setState({
      chats: {
        [chatKey(ACCOUNT, SESSION)]: [
          {
            id: 'c1',
            kind: 'agent',
            title: '讀解析器',
            detail: '',
            isBackground: true,
            startedAt,
            cliId: 'a1',
            model: 'claude-opus-5-5',
            latestStep: {
              id: 's1',
              tool: 'Grep',
              input: { pattern: 'fn parse' },
              state: 'done',
              output: '',
              startedAt,
              isBlocked: false,
            },
          },
        ],
      },
    });
    show(node({ kind: 'daemon', session: SESSION }));
    const row = await screen.findByRole('row');
    expect(row.getAttribute('aria-label')).toMatch(
      /^子代理「讀解析器」，模型：Opus 5\.5，已執行 20 秒，目前：/,
    );
    expect(row.getAttribute('aria-label')).toContain('fn parse');
  });

  it('counts the rest of a conversation’s running tasks in one row', async () => {
    renderWithProviders(
      <Tree aria-label="tasks">
        <ChatTasksMoreItem
          node={{
            kind: 'chatTasksMore',
            key: `chatTasksMore:${SESSION}`,
            holder,
            source: { kind: 'daemon', session: SESSION },
            count: 3,
            children: [],
          }}
          color="blue"
          stagger={0}
        />
      </Tree>,
    );
    const row = await screen.findByRole('row');
    expect(row).toHaveAccessibleName('另有 3 個任務在執行，開啟背景任務');
    expect(screen.getByText('另有 3 個在執行')).toBeVisible();
  });
});
