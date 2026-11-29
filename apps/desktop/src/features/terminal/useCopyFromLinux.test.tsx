import { act, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { describeError } from '@/i18n/errorText';
import { apiError } from '@/ipc/errors';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useCopyFromLinux } from './useCopyFromLinux';

let copy: (text: string) => void = () => {};

function Probe() {
  copy = useCopyFromLinux();
  return <span>probe</span>;
}

/** Renders the hook and waits until it is mounted (the router renders asynchronously). */
async function renderProbe(options?: Parameters<typeof renderWithProviders>[1]) {
  const rendered = renderWithProviders(<Probe />, options);
  await screen.findByText('probe');
  return rendered;
}

describe('copies from Linux', () => {
  it('go to the clipboard with one toast that the next copy replaces', async () => {
    pretendPlatform('mac');
    const { connection, unmount } = await renderProbe();
    const copyText = vi.spyOn(connection.host, 'copyText');

    act(() => copy('npm test'));
    expect(await screen.findByText('已拷貝到剪貼簿')).toBeVisible();
    expect(copyText).toHaveBeenLastCalledWith('npm test');

    act(() => copy('第二次'));
    await waitFor(() => expect(copyText).toHaveBeenLastCalledWith('第二次'));
    await waitFor(() => expect(screen.getAllByText('已拷貝到剪貼簿')).toHaveLength(1));
    unmount();
  });

  it('say 複製 on Windows and English in English', async () => {
    pretendPlatform('windows');
    const { unmount } = await renderProbe();
    act(() => copy('a'));
    expect(await screen.findByText('已複製到剪貼簿')).toBeVisible();
    unmount();

    pretendPlatform('mac');
    const english = await renderProbe({ language: 'en' });
    act(() => copy('b'));
    expect(await screen.findByText('Copied to the clipboard')).toBeVisible();
    english.unmount();
  });

  it('explain a clipboard that refused the text', async () => {
    pretendPlatform('mac');
    const { connection, unmount } = await renderProbe();
    const refusal = apiError('invalid_request', 'the text is too long to copy');
    vi.spyOn(connection.host, 'copyText').mockRejectedValue(refusal);
    act(() => copy('x'));
    expect(await screen.findByText(describeError(refusal, 'zh-TW').title)).toBeVisible();
    expect(screen.queryByText('已拷貝到剪貼簿')).toBeNull();
    unmount();
  });
});
