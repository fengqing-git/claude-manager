import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { describeError } from '@/i18n/errorText';
import { createMockConnection } from '@/ipc/mock';
import type { ApiError } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ErrorNotice } from './ErrorNotice';
import { HypervisorDialog } from './HypervisorDialog';

const unavailable = (reason?: string): ApiError => ({
  code: 'virtualization_unavailable',
  message: 'this build cannot run accounts',
  params: reason ? { reason } : {},
});

function renderDialog(initialStep: 'enable' | 'restart') {
  const connection = createMockConnection({ live: false, latency: 0 });
  const view = renderWithProviders(
    <HypervisorDialog isOpen onOpenChange={() => {}} initialStep={initialStep} />,
    { connection },
  );
  return { ...view, host: connection.host };
}

describe('turning on Windows Hypervisor Platform', () => {
  it('asks for the restart Windows needs, and restarts only on request', async () => {
    const { user, host, unmount } = renderDialog('enable');
    const enable = vi
      .spyOn(host, 'enableHypervisorPlatform')
      .mockResolvedValue({ outcome: 'restart_required' });
    const restart = vi.spyOn(host, 'restartWindows').mockResolvedValue();
    await user.click(await screen.findByRole('button', { name: '開啟' }));
    expect(enable).toHaveBeenCalledTimes(1);
    expect(
      await screen.findByRole('alertdialog', { name: '重新開機以完成設定' }),
    ).toBeInTheDocument();
    expect(restart).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '立即重新開機' }));
    expect(restart).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('says nothing changed when the administrator prompt is declined', async () => {
    const { user, host, unmount } = renderDialog('enable');
    vi.spyOn(host, 'enableHypervisorPlatform').mockResolvedValue({ outcome: 'cancelled' });
    const restart = vi.spyOn(host, 'restartWindows');
    await user.click(await screen.findByRole('button', { name: '開啟' }));
    expect(await screen.findByText('已取消，沒有變更任何設定。')).toBeInTheDocument();
    expect(screen.getByRole('alertdialog', { name: '開啟 Windows Hypervisor 平台' })).toBeVisible();
    expect(restart).not.toHaveBeenCalled();
    unmount();
  });

  it('shows the exit code when DISM fails', async () => {
    const { user, host, unmount } = renderDialog('enable');
    vi.spyOn(host, 'enableHypervisorPlatform').mockResolvedValue({
      outcome: 'failed',
      exitCode: 87,
    });
    await user.click(await screen.findByRole('button', { name: '開啟' }));
    expect(await screen.findByText(/結束碼 87/)).toBeInTheDocument();
    unmount();
  });
});

describe('why Windows cannot run Linux', () => {
  it('names the missing step on Windows and keeps the catalog text on macOS', () => {
    pretendPlatform('windows');
    expect(describeError(unavailable('feature_off'), 'zh-TW').title).toBe(
      '需要開啟「Windows Hypervisor 平台」',
    );
    expect(describeError(unavailable('restart_pending'), 'en').title).toBe(
      'Restart to run the sandbox',
    );
    const verification = describeError(unavailable('runtime_verification_failed'), 'zh-TW');
    expect(verification.title).toBe('Claude Manager 的執行環境沒有通過驗證');
    expect(verification.hint).not.toMatch(/BIOS|Hypervisor/);
    expect(describeError(unavailable('unknown'), 'zh-TW').title).toBe('這台電腦無法執行沙箱');
    pretendPlatform('mac');
    expect(describeError(unavailable('feature_off'), 'zh-TW').title).toBe('這台 Mac 無法執行沙箱');
  });

  it.each([
    ['feature_off', '開啟 Windows Hypervisor 平台'],
    ['restart_pending', '重新開機…'],
    ['runtime_failed', '顯示記錄'],
  ])('offers the fix for %s on Windows', async (reason, label) => {
    pretendPlatform('windows');
    const { unmount } = renderWithProviders(
      <ErrorNotice error={unavailable(reason)} instanceId={ids.work} />,
    );
    expect(await screen.findByRole('button', { name: label })).toBeInTheDocument();
    unmount();
  });

  it('offers no button on macOS or when the BIOS setting is the cause', async () => {
    for (const [platform, reason, title] of [
      ['mac', 'feature_off', '這台 Mac 無法執行沙箱'],
      ['windows', 'not_running', '這台電腦的虛擬化沒有在執行'],
    ] as const) {
      pretendPlatform(platform);
      const { unmount } = renderWithProviders(
        <ErrorNotice error={unavailable(reason)} instanceId={ids.work} />,
      );
      expect(await screen.findByText(title)).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: /Hypervisor|重新開機|顯示記錄/ })).toBeNull();
      unmount();
    }
  });

  it.each(['windows', 'mac'] as const)(
    'shows the runtime verification detail only on Windows (%s)',
    async (platform) => {
      pretendPlatform(platform);
      const detail = 'read Linux assets: EOF while parsing a value at line 1 column 0';
      const error = unavailable('runtime_verification_failed');
      error.params = { ...error.params, detail };
      const { user, unmount } = renderWithProviders(
        <ErrorNotice error={error} instanceId={ids.work} />,
      );
      await user.click(await screen.findByRole('button', { name: '詳細資訊' }));
      if (platform === 'windows') expect(screen.getByText(detail)).toBeVisible();
      else expect(screen.queryByText(detail)).toBeNull();
      unmount();
    },
  );

  it('preserves explicitly supplied details', async () => {
    pretendPlatform('windows');
    const detail = 'existing explicit detail';
    const parameter = 'runtime verification detail';
    const error = unavailable('runtime_verification_failed');
    error.params = { ...error.params, detail: parameter };
    const { user, unmount } = renderWithProviders(
      <ErrorNotice error={error} detail={detail} instanceId={ids.work} />,
    );
    await user.click(await screen.findByRole('button', { name: '詳細資訊' }));
    expect(screen.getByText(detail)).toBeVisible();
    expect(screen.queryByText(parameter)).toBeNull();
    unmount();
  });

  it('ignores runtime parameters on other errors', async () => {
    pretendPlatform('windows');
    const detail = 'runtime verification detail';
    const error: ApiError = { code: 'internal', message: 'failed', params: { detail } };
    const { user, unmount } = renderWithProviders(
      <ErrorNotice error={error} instanceId={ids.work} />,
    );
    await user.click(await screen.findByRole('button', { name: '詳細資訊' }));
    expect(screen.queryByText(detail)).toBeNull();
    unmount();
  });

  it('opens the dialog from the notice', async () => {
    pretendPlatform('windows');
    const { user, unmount } = renderWithProviders(
      <ErrorNotice error={unavailable('feature_off')} instanceId={ids.work} />,
    );
    await user.click(await screen.findByRole('button', { name: '開啟 Windows Hypervisor 平台' }));
    expect(
      await screen.findByRole('alertdialog', { name: '開啟 Windows Hypervisor 平台' }),
    ).toBeInTheDocument();
    unmount();
  });
});
