// An account's card where its Antigravity waits for the person.
import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { MockAgyCase } from '@/ipc/mock/agy/cases';
import { useInstanceById } from '@/ipc/queries';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountRow } from './AccountRow';

let leave = () => {};
afterEach(() => {
  leave();
  leave = () => {};
});

function Row() {
  const view = useInstanceById(ids.personal);
  return view ? <AccountRow view={view} /> : null;
}

function show(which: MockAgyCase) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.agy.play(2, which);
  leave = renderWithProviders(<Row />, { connection }).unmount;
}

describe('an account’s card with Antigravity', () => {
  it.each([
    ['ended', 'Personal 的 Antigravity 需要重新登入。', '登入 Antigravity'],
    ['keyRefused', 'Personal 的 Antigravity 金鑰不能用了。', '更換金鑰'],
    ['suspended', 'Google 停用了 Personal 的 Antigravity。', '查看'],
    ['settingsBroken', 'Personal 的 Antigravity 設定檔有錯。', '查看'],
  ] as const)('says what it waits for, and leads there: %s', async (which, words, way) => {
    show(which);
    const notice = await screen.findByText((text) => text.startsWith(words));
    const status = notice.closest('[role=status]');
    expect(status).toBeInstanceOf(HTMLElement);
    expect(within(status as HTMLElement).getByRole('button', { name: way })).toBeVisible();
  });

  it.each(['apiKey', 'account', 'signedOut'] as const)(
    'has nothing to say where nothing is wrong: %s',
    async (which) => {
      show(which);
      await screen.findAllByText('Antigravity');
      expect(screen.queryByRole('status')).toBeNull();
    },
  );
});
