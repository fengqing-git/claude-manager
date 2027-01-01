// A web server that needs a key is in the app's conversations with Codex, and not in a terminal's
// `codex`: its sheet says so above the accounts, once one of them has Codex. A terminal's `agy` has
// it too.
import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { initialMcpServers } from '@/ipc/mock/mcp';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { McpServerSheet } from './McpServerSheet';

const HINT = /^在終端機裡自己執行 (Codex|Antigravity) 時，暫時用不到這個帶金鑰的伺服器/;

describe('McpServerSheet', () => {
  it.each([
    ['one with a key', 'issue-tracker', { hasCodex: true }, true],
    ['one with a key, where nobody has Codex', 'issue-tracker', {}, false],
    ['one with a key, beside Antigravity', 'issue-tracker', { hasAntigravity: true }, false],
    ['one at an address without a key', 'figma', { hasCodex: true }, false],
    ['a program', 'chrome-devtools', { hasCodex: true }, false],
    ['the older kind, which Codex cannot reach', 'home-assistant', { hasCodex: true }, false],
  ])('says where it cannot be used: %s', async (_, name, has, isSaid) => {
    const server = initialMcpServers().find((one) => one.name === name);
    if (!server) throw new Error(`no server ${name}`);
    const personal = sampleInstance('personal');
    const accounts = [
      sampleInstance('work'),
      { ...personal, instance: { ...personal.instance, hasCodex: false, ...has } },
    ];
    const { unmount } = renderWithProviders(
      <McpServerSheet
        server={server}
        accounts={accounts}
        isOpen
        onOpenChange={() => {}}
        onRemove={() => {}}
      />,
    );
    const access = await screen.findByRole('region', { name: '可以使用的帳號' });
    expect(within(access).getAllByRole('switch')).toHaveLength(2);
    expect(within(access).queryAllByText(HINT)).toHaveLength(isSaid ? 1 : 0);
    unmount();
  });
});
