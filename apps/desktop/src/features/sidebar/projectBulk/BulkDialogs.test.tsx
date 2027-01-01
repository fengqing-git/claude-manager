import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { Language, Provider } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ConversationNode } from '../sidebarTree';
import { BulkDialogs } from './BulkDialogs';
import { ASK_ABOVE, type Candidate } from './bulkRules';
import type { ProjectBulk } from './useProjectBulk';

function candidate(provider: Provider, index: number): Candidate {
  const session = `session-${index}`;
  const node: ConversationNode = {
    kind: 'conversation',
    key: session,
    session,
    tab: null,
    indexed: null,
    provider,
    project: '/app',
    projectPath: '/app',
    isLinuxOnly: false,
    children: [],
  };
  return { node, session };
}

/** The question before as many as it takes to be asked open, the first of them with `agents`. */
function ask(agents: readonly Provider[], rest: Provider = 'claude', language?: Language) {
  const candidates = Array.from({ length: ASK_ABOVE + 1 }, (_, index) =>
    candidate(agents[index] ?? rest, index),
  );
  const bulk: ProjectBulk = {
    countsOf: vi.fn(),
    run: null,
    openAll: vi.fn(),
    closeAll: vi.fn(),
    closeOthers: vi.fn(),
    stop: vi.fn(),
    opening: {
      project: '/app',
      name: 'app',
      candidates,
      plan: { free: candidates, elsewhere: [] },
      facts: { needsStart: false, isBesideDesktop: false },
    },
    answerOpen: vi.fn(),
    closing: null,
    answerClose: vi.fn(),
  };
  return renderWithProviders(
    <BulkDialogs view={sampleInstance('work')} bulk={bulk} titleOf={(key) => key} />,
    language ? { language } : {},
  );
}

describe('what many conversations take once open', () => {
  it.each([
    [
      'a program each with Claude',
      [],
      'claude',
      '每段對話都會執行一個 Claude Code 程式，佔用一些記憶體。它們會一段接一段開啟，中途可以停下。',
    ],
    [
      'said of those with Claude alone among others',
      ['codex', 'codex'],
      'claude',
      '每段和 Claude 的對話都會執行一個 Claude Code 程式，佔用一些記憶體。對話會一段接一段開啟，中途可以停下。',
    ],
    ['nothing of the kind with Codex', [], 'codex', '對話會一段接一段開啟，中途可以停下。'],
    [
      'a program each with Antigravity',
      [],
      'antigravity',
      '每段對話都會執行一個 Antigravity 程式，佔用一些記憶體。它們會一段接一段開啟，中途可以停下。',
    ],
    [
      'said of no one program where there are two',
      ['claude'],
      'antigravity',
      '每段對話都會執行一個自己的程式，佔用一些記憶體。它們會一段接一段開啟，中途可以停下。',
    ],
    [
      'said of both that run one each beside Codex',
      ['claude', 'codex'],
      'antigravity',
      'Claude 和 Antigravity 的對話，每段都會執行一個自己的程式，佔用一些記憶體。對話會一段接一段開啟，中途可以停下。',
    ],
  ] as const)('is %s', async (_, agents, rest, words) => {
    const { unmount } = ask(agents, rest);
    const asked = await screen.findByRole('alertdialog', { name: '要開啟 6 段對話嗎？' });
    expect(asked).toHaveAccessibleDescription(words);
    unmount();
  });

  it.each([
    ['claude', /^Each one runs a Claude Code of its own and takes some memory\./],
    ['antigravity', /^Each one runs an Antigravity of its own and takes some memory\./],
  ] as const)('reads well in English with %s', async (provider, words) => {
    const { unmount } = ask([], provider, 'en');
    expect(await screen.findByRole('alertdialog')).toHaveAccessibleDescription(words);
    unmount();
  });
});
