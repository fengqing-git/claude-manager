import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { KnownEngines } from '@/features/engines/engineModel';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountLogin } from './AccountLogin';

const OUT = { state: 'signed_out' } as const;

function show(engines: KnownEngines, signedInAs: string | null = null) {
  const status = { ...sampleInstance('personal').status, signedInAs, engines };
  return renderWithProviders(<AccountLogin status={status} />);
}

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
