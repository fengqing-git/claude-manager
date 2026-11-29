import type { HostBridge } from '@/ipc/client';
import { toApiError } from '@/ipc/errors';
import { isWindows } from '@/lib/platform';

/** The copy of the license texts each release publishes; the Windows installer carries none. */
export function releaseLicensesUrl(version: string): string {
  const tag = encodeURIComponent(`v${version}`);
  return `https://github.com/zoefix/claude-manager/releases/download/${tag}/THIRD-PARTY-LICENSES.txt`;
}

/**
 * Shows the third-party license texts: the copy the macOS app carries, or else (Windows, or a
 * build without one) the copy published with this version's release.
 */
export async function openLicenses(
  host: Pick<HostBridge, 'appVersion' | 'openLicenses' | 'openExternal'>,
): Promise<void> {
  if (!isWindows()) {
    try {
      await host.openLicenses();
      return;
    } catch (error) {
      if (toApiError(error).code !== 'not_found') throw error;
    }
  }
  await host.openExternal(releaseLicensesUrl(host.appVersion));
}
