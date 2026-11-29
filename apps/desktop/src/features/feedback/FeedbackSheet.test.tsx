import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { SubmitFeedback } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { FeedbackSheet } from './FeedbackSheet';

function submissions(call: { mock: { calls: unknown[][] } }): SubmitFeedback[] {
  return call.mock.calls
    .filter(([method]) => method === 'feedback.submit')
    .map(([, params]) => params as SubmitFeedback);
}

async function ready() {
  await screen.findAllByText('背景服務記錄', {}, { timeout: 4000 });
}

describe('FeedbackSheet', () => {
  it('sends a bug report with the cleaned logs and shows its number', async () => {
    const onOpenChange = vi.fn();
    const { user, connection, unmount } = renderWithProviders(
      <FeedbackSheet isOpen onOpenChange={onOpenChange} />,
    );
    const call = vi.spyOn(connection.client, 'call');
    await ready();
    const attached = screen.getByRole('region', { name: '將會送出的資料' });
    expect(within(attached).getAllByRole('checkbox', { checked: true }).length).toBeGreaterThan(5);
    expect(screen.getByRole('checkbox', { name: /也附上原始當機傾印/ })).not.toBeChecked();

    await user.click(screen.getByRole('button', { name: '送出' }));
    expect(await screen.findByText('請簡短描述一下。')).toBeVisible();

    await user.type(screen.getByLabelText(/摘要/), '帳號瀏覽器一開啟就自動關閉');
    await user.type(screen.getByLabelText('詳細說明'), '按下地球按鈕後視窗就消失');
    await user.click(screen.getByRole('button', { name: '送出' }));
    expect(await screen.findByText('已收到你的回報，謝謝！', {}, { timeout: 4000 })).toBeVisible();
    expect(screen.getByText('回報編號')).toBeVisible();

    const [sent] = submissions(call);
    expect(sent?.kind).toBe('bug');
    expect(sent?.title).toBe('帳號瀏覽器一開啟就自動關閉');
    expect(sent?.includeCrashDumps).toBe(false);
    expect(sent?.items).toContain('system.json');
    expect(sent?.items.some((name) => name.endsWith('.dmp'))).toBe(false);

    await user.click(screen.getByRole('button', { name: '完成' }));
    expect(onOpenChange).toHaveBeenCalledWith(false);
    // A sent draft is the daemon's to forget; the app never discards it.
    expect(call.mock.calls.some(([method]) => method === 'feedback.discard')).toBe(false);
    unmount();
  });

  it('attaches nothing to a suggestion unless asked, and raw dumps only with consent', async () => {
    const { user, connection, unmount } = renderWithProviders(
      <FeedbackSheet isOpen onOpenChange={vi.fn()} />,
    );
    const call = vi.spyOn(connection.client, 'call');
    await ready();
    await user.click(screen.getByRole('radio', { name: '功能建議' }));
    expect(screen.queryByRole('region', { name: '將會送出的資料' })).toBeNull();
    await user.type(screen.getByLabelText(/摘要/), '讓帳號可以依名稱排序');
    await user.click(screen.getByRole('button', { name: '送出' }));
    await screen.findByText('已收到你的回報，謝謝！', {}, { timeout: 4000 });
    expect(submissions(call)[0]?.items).toEqual([]);
    unmount();

    const second = renderWithProviders(<FeedbackSheet isOpen onOpenChange={vi.fn()} />);
    const secondCall = vi.spyOn(second.connection.client, 'call');
    await ready();
    await second.user.click(screen.getByRole('checkbox', { name: /也附上原始當機傾印/ }));
    await second.user.type(screen.getByLabelText(/摘要/), '瀏覽器當掉');
    await second.user.click(screen.getByRole('button', { name: '送出' }));
    await screen.findByText('已收到你的回報，謝謝！', {}, { timeout: 4000 });
    const [withDumps] = submissions(secondCall);
    expect(withDumps?.includeCrashDumps).toBe(true);
    expect(withDumps?.items.some((name) => name.endsWith('.dmp'))).toBe(true);
    second.unmount();
  });

  it('keeps the report after a failed send and tries again from there', async () => {
    const { user, connection, unmount } = renderWithProviders(
      <FeedbackSheet isOpen onOpenChange={vi.fn()} />,
    );
    const call = vi.spyOn(connection.client, 'call');
    await ready();
    await user.type(screen.getByLabelText(/摘要/), 'offline 時送不出去');
    await user.click(screen.getByRole('button', { name: '送出' }));
    expect(await screen.findByText('回報沒有送出', {}, { timeout: 4000 })).toBeVisible();
    expect(screen.getByText(/再試一次會從中斷的地方接著送/)).toBeVisible();

    await user.click(screen.getByRole('button', { name: '再試一次' }));
    expect(await screen.findByText('已收到你的回報，謝謝！', {}, { timeout: 4000 })).toBeVisible();
    const sent = submissions(call);
    expect(sent).toHaveLength(2);
    expect(sent[1]?.draft).toBe(sent[0]?.draft);
    unmount();
  });

  it('asks before throwing away what was written, then forgets the draft', async () => {
    const onOpenChange = vi.fn();
    const { user, connection, unmount } = renderWithProviders(
      <FeedbackSheet isOpen onOpenChange={onOpenChange} />,
    );
    const call = vi.spyOn(connection.client, 'call');
    await ready();
    await user.type(screen.getByLabelText(/摘要/), '想到一半');
    await user.click(screen.getByRole('button', { name: '取消' }));
    const dialog = await screen.findByRole('alertdialog', { name: '要捨棄這份回報嗎？' });
    await user.click(within(dialog).getByRole('button', { name: '繼續編輯' }));
    expect(onOpenChange).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: '取消' }));
    await user.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', { name: '捨棄' }),
    );
    expect(onOpenChange).toHaveBeenCalledWith(false);
    await waitFor(() =>
      expect(call.mock.calls.some(([method]) => method === 'feedback.discard')).toBe(true),
    );
    unmount();
  });

  it('takes a pasted screenshot', async () => {
    const { unmount } = renderWithProviders(<FeedbackSheet isOpen onOpenChange={vi.fn()} />);
    await ready();
    const picture = new File([new Uint8Array([0x89, 0x50, 0x4e, 0x47])], 'shot.png', {
      type: 'image/png',
    });
    const paste = new Event('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(paste, 'clipboardData', { value: { files: [picture] } });
    fireEvent(document, paste);
    expect(await screen.findByRole('img', { name: 'shot.png' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '移除「shot.png」' })).toBeVisible();
    unmount();
  });
});
