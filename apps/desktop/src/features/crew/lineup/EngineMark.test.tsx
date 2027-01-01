import { screen } from '@testing-library/react';
import { expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { MockEngineCase } from '@/ipc/mock/engines';
import type { ClaudeEngine } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { EngineMark } from './EngineMark';

it.each<[MockEngineCase, ClaudeEngine, string]>([
  ['both', 'desktop', '桌面版 · studio@example.com'],
  ['cliApi', 'cli', 'CLI · 用 API 登入'],
  ['cliApiBefore', 'cli', 'CLI · 用 API 登入'],
  ['cliTerminal', 'cli', 'CLI · 只在終端機裡用 API 登入'],
  ['desktopApi', 'desktop', '桌面版 · 用 API 登入'],
])('a card’s engine says on hover what it is signed in with: %s', async (which, engine, words) => {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.engines(2, which);
  const { user, unmount } = renderWithProviders(
    <EngineMark account={ids.personal} engine={engine} onPress={() => undefined} />,
    { connection },
  );
  const mark = await screen.findByRole('button');
  // A first move of the mouse, which a hover alone does not count as.
  await user.pointer({ target: document.body });
  await user.hover(mark);
  expect(await screen.findByRole('tooltip')).toHaveTextContent(words);
  unmount();
});
