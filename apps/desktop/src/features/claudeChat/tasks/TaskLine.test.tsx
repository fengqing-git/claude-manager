import { screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { TaskLine } from './TaskLine';
import type { BackgroundTask } from './taskModel';

vi.mock('../chatRoute', async (original) => ({
  ...(await original<typeof import('../chatRoute')>()),
  send: vi.fn(),
}));
vi.mock('../chatActions', async (original) => ({
  ...(await original<typeof import('../chatActions')>()),
  showChatPane: vi.fn(),
}));

const TAB = 'tab';
const BRANCH = 'worktree-agent-a1b2';

function task(id: string, over: Partial<BackgroundTask> = {}): BackgroundTask {
  return {
    id,
    kind: 'agent',
    title: `任務 ${id}`,
    detail: '',
    command: '',
    state: 'done',
    isBackground: true,
    startedAt: 1000,
    endedAt: 13_000,
    cliId: id,
    steps: [],
    summary: '',
    result: '',
    isHandedBack: false,
    isCleared: false,
    model: null,
    effort: null,
    branch: null,
    ...over,
  };
}

const tool = (id: string) => ({
  kind: 'tool' as const,
  id,
  tool: 'Agent',
  input: {},
  state: 'done' as const,
  output: '',
  isTask: true as const,
});

function seed(tasks: readonly BackgroundTask[]) {
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', tasks } } });
}

beforeEach(() => {
  useChatStore.setState({ chats: {} });
});

describe('a subagent working in its own worktree', () => {
  it('carries its branch on its line, after what it is doing', async () => {
    seed([task('a', { branch: BRANCH, model: 'claude-opus-5-5', effort: 'high' })]);
    renderWithProviders(<TaskLine tabId={TAB} tools={[tool('a')]} />);
    const line = await screen.findByRole('button', { name: /子代理：任務 a/ });
    // Read out as words; the glyph and the bare name are for the eye.
    expect(line).toHaveAccessibleName(
      /^子代理：任務 a\s*分支 worktree-agent-a1b2\s*模型：Opus 5\.5，思考強度：High\s*12s/,
    );
    const shown = within(line).getByText(BRANCH);
    expect(shown).toHaveAttribute('aria-hidden', 'true');
    expect(shown.parentElement).toHaveClass('branch');
    expect(shown.parentElement).toHaveAttribute('title', BRANCH);
    expect(shown.parentElement?.querySelector('.lucide-git-branch')).not.toBeNull();
  });

  it('says nothing of a branch for a subagent that works in the session’s folder', async () => {
    seed([task('a')]);
    renderWithProviders(<TaskLine tabId={TAB} tools={[tool('a')]} />);
    const line = await screen.findByRole('button', { name: /子代理：任務 a/ });
    expect(line).not.toHaveAccessibleName(/分支/);
    expect(line.querySelector('.branch')).toBeNull();
  });

  it('leaves the branches to the panel when one line stands for several tasks', async () => {
    seed([task('a', { branch: BRANCH }), task('b', { branch: 'worktree-agent-c3d4' })]);
    renderWithProviders(<TaskLine tabId={TAB} tools={[tool('a'), tool('b')]} />);
    const line = await screen.findByRole('button', { name: /2 個背景任務/ });
    expect(line.querySelector('.branch')).toBeNull();
  });
});

describe('one line for several tasks', () => {
  it('says that one of them was stopped, as it does of one that failed', async () => {
    seed([task('a'), task('b', { state: 'stopped' })]);
    renderWithProviders(<TaskLine tabId={TAB} tools={[tool('a'), tool('b')]} />);
    const line = await screen.findByRole('button', { name: /2 個背景任務/ });
    expect(within(line).getByText('已停止')).toBeInTheDocument();
    expect(within(line).queryByText('失敗')).toBeNull();
  });
});
