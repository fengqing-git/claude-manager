import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { SignInEndReason } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SignedOutNotice } from './SignedOutNotice';

const REASONS: Record<SignInEndReason, string> = {
  refreshReuse: '登入資料更新到一半被打斷（常發生在電腦睡眠前後），伺服器為了安全結束了這次登入。',
  admin: '管理員結束了這台電腦的登入。',
  removed: '這台電腦已從你的會員帳戶移除。',
  banned: '這個會員帳戶已停用，請聯絡客服。',
  expired: '這台電腦的登入已過期。',
  unknown: '伺服器結束了這台電腦的登入。',
};

/** The router renders a moment later. */
function notice() {
  return screen.findByRole('region', { name: '這台電腦已被登出' });
}

describe('SignedOutNotice', () => {
  it('says each reason the server gives in words', async () => {
    for (const [reason, text] of Object.entries(REASONS)) {
      const view = renderWithProviders(
        <SignedOutNotice ended={{ reason: reason as SignInEndReason, phones: 0 }} />,
      );
      const region = await notice();
      expect(within(region).getByText(text)).toBeInTheDocument();
      // Without phones paired, none are mentioned.
      expect(within(region).queryByText(/手機/)).toBeNull();
      view.unmount();
    }
  });

  it('names no way back for the phones of a suspended membership', async () => {
    const view = renderWithProviders(<SignedOutNotice ended={{ reason: 'banned', phones: 1 }} />);
    const region = await notice();
    expect(within(region).getByText('配對的 1 支手機也一起登出了。')).toBeInTheDocument();
    expect(within(region).queryByText(/設定 › 手機/)).toBeNull();
    view.unmount();
  });

  it('reads the title first, then why, then what to do', async () => {
    const view = renderWithProviders(
      <SignedOutNotice ended={{ reason: 'refreshReuse', phones: 3 }} />,
    );
    const texts = [...(await notice()).querySelectorAll('h2, p')].map((node) => node.textContent);
    expect(texts).toEqual([
      '這台電腦已被登出',
      REASONS.refreshReuse,
      '配對的 3 支手機也一起登出了。',
      '重新登入後，到「設定 › 手機」重新加入。',
    ]);
    view.unmount();
  });
});
