import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { KnownEngines } from '@/features/engines/engineModel';
import { createMockConnection } from '@/ipc/mock';
import type { MockEngineCase } from '@/ipc/mock/engines';
import type { InstanceStatus } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountLogin } from './AccountLogin';

const OUT = { state: 'signed_out' } as const;

function show(engines: KnownEngines, signedInAs: string | null = null) {
  const status = { ...sampleInstance('personal').status, signedInAs, engines };
  return renderWithProviders(<AccountLogin status={status} />);
}

/** As the preview has an account in a case; `patch` is what its status says besides. */
async function showCase(which: MockEngineCase, patch: Partial<InstanceStatus> = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.engines(2, which);
  const { status } = await connection.client.call('instance.get', { instance: ids.personal });
  connection.dispose();
  return renderWithProviders(<AccountLogin status={{ ...status, ...patch }} />);
}

const lineOf = async (said: string) => (await screen.findByText(said)).closest('p');

describe('an account that names nobody', () => {
  it.each([
    [undefined, '尚未登入'],
    ['api', '桌面版：用 API 登入'],
    ['unsure', '桌面版：不確定是否登入'],
  ] as const)('says only what is known of Claude Desktop (%s)', async (desktopSignIn, said) => {
    const { unmount } = show({
      cli: OUT,
      desktop: OUT,
      ...(desktopSignIn ? { desktopSignIn } : {}),
    });
    expect(await screen.findByText(said)).toBeVisible();
    unmount();
  });
});

it('names Claude Code’s own account whatever is known of Claude Desktop', async () => {
  const email = 'cli@example.com';
  const { unmount } = show(
    { cli: { state: 'ready', email }, desktop: OUT, auto: 'cli', desktopSignIn: 'api' },
    email,
  );
  expect(await screen.findByText(email)).toBeVisible();
  expect(screen.queryByText(/API/)).toBeNull();
  unmount();
});

describe('an account whose CLI works without an account', () => {
  it.each([
    ['cliApi', '用 API 登入', 'lucide-key-round'],
    ['cliApiBefore', '用 API 登入', 'lucide-key-round'],
    ['cliToken', '用長期權杖登入', 'lucide-key-round'],
    ['cliUnsure', '已登入，看不出是哪一種', 'lucide-circle-user'],
  ] as const)('is signed in, and says with what (%s)', async (which, said, icon) => {
    const { container, unmount } = await showCase(which);
    const line = await lineOf(said);
    expect(line).toHaveAttribute('data-signed-in');
    expect(line).toHaveAttribute('title', said);
    expect(line?.querySelector('svg')).toHaveClass(icon);
    expect(container).not.toHaveTextContent(/未登入|@/);
    unmount();
  });

  it('does not say that the sign-in of the account before has ended', async () => {
    const { container, unmount } = await showCase('cliApiBefore', { signInEnded: true });
    expect(await lineOf('用 API 登入')).not.toHaveAttribute('data-sign-in-ended');
    expect(container).not.toHaveTextContent('hello@example.net');
    expect(screen.queryByTitle('需要重新登入')).toBeNull();
    unmount();
  });

  it.each([[false], [true]])(
    'has a line of its own beside the account of Claude Desktop (one sign-in: %s)',
    async (isOneSignIn) => {
      const email = 'studio@example.com';
      const { container, unmount } = show(
        {
          cli: { state: 'ready', signInKind: 'api' },
          desktop: { state: 'ready', email },
          auto: 'cli',
          ...(isOneSignIn ? { isOneSignIn } : {}),
        },
        email,
      );
      expect(await screen.findByText('CLI：用 API 登入')).toBeInTheDocument();
      expect(screen.getByText('桌面版：studio@example.com')).toBeInTheDocument();
      expect(screen.getByText('用 API 登入')).toBeVisible();
      expect(screen.getByText(email)).toBeVisible();
      expect(container.querySelectorAll('p')).toHaveLength(2);
      expect(container.querySelector('.lucide-key-round')).not.toBeNull();
      unmount();
    },
  );
});

describe('an account with a key that only its terminals read', () => {
  it('says so, and what to do about it, but not that it is signed in', async () => {
    const { container, unmount } = await showCase('cliTerminal');
    const line = await lineOf('只在終端機裡用 API 登入');
    expect(line).not.toHaveAttribute('data-signed-in');
    expect(line).toHaveAttribute('title', expect.stringContaining('對話讀不到 ~/.bashrc'));
    expect(line?.querySelector('svg')).toHaveClass('lucide-key-round');
    expect(container).not.toHaveTextContent('未登入');
    unmount();
  });

  it('says so no more once they declined another one', async () => {
    const { container, unmount } = show({
      cli: OUT,
      desktop: OUT,
      terminalSignIn: 'api',
      apiKey: 'refused',
    });
    expect(await lineOf('尚未登入')).toHaveAttribute('title', expect.stringContaining('/config'));
    expect(container).not.toHaveTextContent(/終端機裡用|bashrc/);
    unmount();
  });

  it('names the account of Claude Desktop, which conversations work with, before that', async () => {
    const email = 'studio@example.com';
    const { container, unmount } = show(
      {
        cli: OUT,
        desktop: { state: 'needs_authorization', email },
        auto: 'desktop',
        terminalSignIn: 'api',
      },
      email,
    );
    expect(await screen.findByText(email)).toBeVisible();
    expect(container).not.toHaveTextContent('API');
    unmount();
  });
});

describe('an account with a key that the person declined', () => {
  const WHY =
    /。這個帳號設了 API 金鑰（ANTHROPIC_API_KEY），但你沒有同意 .*「Use custom API key」。$/;

  it('is signed out as ever, and says on hover how to use the key', async () => {
    const { unmount } = await showCase('cliKeyDeclined');
    const line = await lineOf('尚未登入');
    expect(line).not.toHaveAttribute('data-signed-in');
    expect(line).toHaveAttribute('title', expect.stringMatching(WHY));
    expect(line).toHaveAttribute('title', expect.stringMatching(/^尚未登入。/));
    expect(line?.querySelector('svg')).toHaveClass('lucide-circle-user');
    unmount();
  });

  it('still names the account whose sign-in ended', async () => {
    const { unmount } = await showCase('cliEndedKeyDeclined');
    const line = await lineOf('hello@example.net');
    expect(line).toHaveAttribute('data-sign-in-ended');
    expect(line).toHaveAttribute('title', expect.stringMatching(/^需要重新登入。/));
    expect(line).toHaveAttribute('title', expect.stringMatching(WHY));
    unmount();
  });

  it('says it of the CLI alone where Claude Desktop has another account', async () => {
    const { unmount } = show(
      {
        cli: { state: 'ended', email: 'cli@example.com' },
        desktop: { state: 'ready', email: 'studio@example.com' },
        auto: 'cli',
        apiKey: 'refused',
      },
      'cli@example.com',
    );
    expect(await lineOf('cli@example.com')).toHaveAttribute('title', expect.stringMatching(WHY));
    expect(await lineOf('studio@example.com')).toHaveAttribute(
      'title',
      '桌面版：studio@example.com',
    );
    unmount();
  });

  it.each(['cliKeyUnasked', 'nobody', 'cliEnded'] as const)(
    'is none it has yet to be asked about, nor one that is not there (%s)',
    async (which) => {
      const { container, unmount } = await showCase(which);
      await waitFor(() => expect(container.querySelector('p')).not.toBeNull());
      expect(container.innerHTML).not.toContain('/config');
      unmount();
    },
  );
});
