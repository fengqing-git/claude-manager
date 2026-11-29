import { describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { openLicenses, releaseLicensesUrl } from './licenses';

const platform = vi.hoisted(() => ({ windows: false }));
vi.mock('@/lib/platform', async (original) => ({
  ...(await original<typeof import('@/lib/platform')>()),
  isWindows: () => platform.windows,
}));

const URL_0_1_53 =
  'https://github.com/zoefix/claude-manager/releases/download/v0.1.53/THIRD-PARTY-LICENSES.txt';

function fakeHost(bundled: () => Promise<void>) {
  return {
    appVersion: '0.1.53',
    openLicenses: vi.fn(bundled),
    openExternal: vi.fn(async (_url: string) => {}),
  };
}

describe('the third-party license texts', () => {
  it('are published with each release, under its tag', () => {
    expect(releaseLicensesUrl('0.1.53')).toBe(URL_0_1_53);
  });

  it('open from the app on macOS', async () => {
    platform.windows = false;
    const host = fakeHost(async () => {});
    await openLicenses(host);
    expect(host.openLicenses).toHaveBeenCalledTimes(1);
    expect(host.openExternal).not.toHaveBeenCalled();
  });

  it("open the release's copy when the app carries none", async () => {
    platform.windows = false;
    const host = fakeHost(async () => {
      throw new DaemonError(
        apiError('not_found', 'this build carries no third-party license texts'),
      );
    });
    await openLicenses(host);
    expect(host.openExternal).toHaveBeenCalledWith(URL_0_1_53);
  });

  it('say when the copy in the app could not be opened', async () => {
    platform.windows = false;
    const host = fakeHost(async () => {
      throw new DaemonError(apiError('internal', 'could not open the license texts'));
    });
    await expect(openLicenses(host)).rejects.toThrow('could not open the license texts');
    expect(host.openExternal).not.toHaveBeenCalled();
  });

  it("open the release's copy on Windows, whose installer carries none", async () => {
    platform.windows = true;
    const host = fakeHost(async () => {});
    await openLicenses(host);
    expect(host.openLicenses).not.toHaveBeenCalled();
    expect(host.openExternal).toHaveBeenCalledWith(URL_0_1_53);
  });
});
