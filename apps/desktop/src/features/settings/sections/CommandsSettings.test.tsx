import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { ShortcutStatus } from '@/ipc/types';
import { WINDOWS_USER_PATH } from '@/lib/pathTarget';
import { pretendPlatform, stubShortcuts } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CommandsSettings } from './CommandsSettings';

function shortcutStatus(dir: string, rcFile: string | null): ShortcutStatus {
  return {
    installed: true,
    dir,
    managerName: 'cm',
    shell: null,
    dirOnPath: rcFile !== null,
    shellProblem: null,
    rcFile,
    commands: [
      {
        name: 'cm',
        instance: null,
        link: 'installed',
        resolution: { kind: rcFile ? 'ours' : 'notFound' },
      },
    ],
  };
}

describe('commands settings', () => {
  it('says what it is checking', async () => {
    pretendPlatform('windows');
    const connection = createMockConnection({ live: false, latency: 0 });
    stubShortcuts(connection, null);
    const first = renderWithProviders(<CommandsSettings />, { connection });
    expect(await screen.findByText('正在確認 PATH 設定…')).toBeVisible();
    first.unmount();

    pretendPlatform('mac');
    const macConnection = createMockConnection({ live: false, latency: 0 });
    stubShortcuts(macConnection, null);
    const second = renderWithProviders(<CommandsSettings />, {
      connection: macConnection,
      language: 'en',
    });
    expect(await screen.findByText('Asking your login shell…')).toBeVisible();
    second.unmount();
  });

  it('talks about the user PATH variable on Windows', async () => {
    pretendPlatform('windows');
    const dir = String.raw`C:\Users\me\.local\bin`;
    const connection = createMockConnection({ live: false, latency: 0 });
    stubShortcuts(connection, shortcutStatus(dir, null), shortcutStatus(dir, WINDOWS_USER_PATH));
    const { user, unmount } = renderWithProviders(<CommandsSettings />, { connection });

    // The PATH row itself carries the problem, what fixing it changes, and the fix.
    expect(await screen.findByText(`${dir} 不在 PATH 中`)).toBeVisible();
    expect(screen.getByText('會把這個資料夾加入使用者 PATH 環境變數，可完整移除')).toBeVisible();
    expect(screen.getByText(dir)).toBeVisible();
    expect(document.body.textContent).not.toContain('.zshrc');

    await user.click(screen.getByRole('button', { name: '幫我加入 PATH' }));
    expect(
      await screen.findByText(
        `已把 ${dir} 加入使用者 PATH 環境變數。請開一個新的終端機視窗再使用，已開啟的視窗不會套用。`,
      ),
    ).toBeVisible();
    expect(screen.getByText('已加入使用者 PATH 環境變數')).toBeVisible();
    expect(screen.queryByText(`${dir} 不在 PATH 中`)).toBeNull();

    await user.click(screen.getByRole('button', { name: '解除安裝…' }));
    expect(
      await screen.findByText(
        `會刪除 Claude Manager 在 ${dir} 建立的執行檔，以及它在使用者 PATH 環境變數加入的項目。其他檔案都不會改動。`,
      ),
    ).toBeVisible();
    unmount();
  });

  it('keeps talking about the shell startup file on macOS', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    stubShortcuts(
      connection,
      shortcutStatus('/Users/me/.local/bin', null),
      shortcutStatus('/Users/me/.local/bin', '/Users/me/.zshrc'),
    );
    const { user, unmount } = renderWithProviders(<CommandsSettings />, {
      connection,
      language: 'en',
    });

    expect(await screen.findByText('~/.local/bin isn’t in your PATH')).toBeVisible();
    expect(screen.getByText('Adds a block to ~/.zshrc that can be removed')).toBeVisible();

    await user.click(screen.getByRole('button', { name: 'Add to PATH for me' }));
    expect(
      await screen.findByText(
        'Added ~/.local/bin to PATH in ~/.zshrc. Open a new terminal to use the commands.',
      ),
    ).toBeVisible();
    expect(screen.getByText('Added to ~/.zshrc')).toBeVisible();
    unmount();
  });

  it('shows what overrides a command in its own row, with the way out', async () => {
    pretendPlatform('mac');
    const { unmount } = renderWithProviders(<CommandsSettings />);

    expect(await screen.findByText('已安裝 5 個指令')).toBeVisible();
    expect(screen.getByText(/^被 alias 蓋過：/)).toBeVisible();
    expect(screen.getByText('被蓋過')).toBeVisible();
    expect(screen.getAllByText('已安裝')).toHaveLength(4);
    expect(screen.getByText('移除或改名這些 alias、function 或程式，再開新的終端機')).toBeVisible();
    unmount();
  });
});
