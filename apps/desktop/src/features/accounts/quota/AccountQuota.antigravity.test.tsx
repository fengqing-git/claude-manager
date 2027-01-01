// Antigravity's lines on an account's card: each group of its models has windows of its own, and
// a key is paid by use.
import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { MockAgyCase } from '@/ipc/mock/agy/cases';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import { useInstanceById } from '@/ipc/queries';
import type { Language } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountQuota } from './AccountQuota';

let leave = () => {};
afterEach(() => {
  leave();
  leave = () => {};
});

function Quota() {
  const view = useInstanceById(ids.personal);
  return view ? <AccountQuota view={view} /> : null;
}

function show(
  which: MockAgyCase,
  {
    isAlone,
    codex,
    language,
  }: { isAlone?: boolean; codex?: MockCodexCase; language?: Language } = {},
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  if (codex) connection.scenarios.codex.play(2, codex);
  connection.scenarios.agy.play(2, which, isAlone);
  const view = renderWithProviders(<Quota />, { connection, ...(language ? { language } : {}) });
  leave = view.unmount;
}

const group = (name: string) => screen.findByRole('group', { name });
const bars = (of: HTMLElement) =>
  within(of)
    .getAllByRole('meter')
    .map((meter) => meter.getAttribute('aria-valuetext'));

describe('Antigravity’s quotas on an account’s card', () => {
  it('has a line for each group of its models, under its name', async () => {
    show('account', { codex: 'signedIn' });
    const antigravity = await group('Antigravity 的額度');
    expect(within(antigravity).getByText('Antigravity')).toBeVisible();
    const parts = within(antigravity).getAllByRole('group');
    expect(parts.map((part) => part.getAttribute('aria-label'))).toEqual(['Gemini', '其他模型']);
    for (const part of parts) {
      expect(bars(part)).toEqual([
        expect.stringMatching(/^5 小時額度/),
        expect.stringMatching(/^每週額度/),
      ]);
    }
    expect(within(await group('Codex 的額度')).getAllByRole('meter')).toHaveLength(2);
  });

  it('has as many groups and windows as were read, be it one of each', async () => {
    show('accountStarter');
    const antigravity = await group('Antigravity 的額度');
    const parts = within(antigravity).getAllByRole('group');
    expect(parts.map((part) => part.getAttribute('aria-label'))).toEqual(['Gemini']);
    expect(bars(antigravity)).toEqual([expect.stringMatching(/^每週額度/)]);
  });

  it('names no agent where there is no other', async () => {
    show('account', { isAlone: true });
    const antigravity = await group('Antigravity 的額度');
    expect(within(antigravity).queryByText('Antigravity')).toBeNull();
    expect(within(antigravity).getByText('Gemini')).toBeVisible();
    expect(screen.queryByRole('group', { name: 'Claude 的額度' })).toBeNull();
  });

  it.each(['apiKey', 'apiKeyOwnAddress'] as const)(
    'says of a key that it has none, and never a zero (%s)',
    async (which) => {
      show(which);
      const antigravity = await group('Antigravity 的額度');
      expect(within(antigravity).getByText('用的是 API，沒有方案額度')).toBeVisible();
      expect(within(antigravity).queryByRole('meter')).toBeNull();
      expect(within(await group('Claude 的額度')).getAllByRole('meter')).toHaveLength(2);
    },
  );

  it('has no line before anybody signed in', async () => {
    show('signedOut');
    await group('Claude 的額度');
    expect(screen.queryByRole('group', { name: 'Antigravity 的額度' })).toBeNull();
  });

  it.each([
    ['zh-CN', 'Antigravity 的额度', '其他模型'],
    ['en', 'Antigravity usage', 'Other models'],
    ['ja', 'Antigravity の使用量', 'ほかのモデル'],
  ] as const)('names the groups in %s', async (language, name, other) => {
    show('account', { language });
    expect(within(await group(name)).getByRole('group', { name: other })).toBeInTheDocument();
  });
});
