import { fireEvent, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { GeneralSection } from './GeneralSection';

function General({ id }: { id: string }) {
  const view = useInstanceById(id);
  return view ? <GeneralSection view={view} /> : null;
}

describe('an account’s name', () => {
  it('leaves Enter and Esc that only pick a Chinese candidate to the input method', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const { unmount } = renderWithProviders(<General id={ids.work} />, { connection });
    const field = await screen.findByRole('textbox', { name: '名稱' });
    const updates = () => call.mock.calls.filter(([method]) => method === 'instance.update');

    fireEvent.change(field, { target: { value: '工作' } });
    // WebKit tells these by keyCode 229 alone, with isComposing false.
    fireEvent.keyDown(field, { key: 'Enter', keyCode: 229 });
    fireEvent.keyDown(field, { key: 'Escape', keyCode: 229 });
    fireEvent.keyDown(field, { key: 'Enter', isComposing: true });
    expect(updates()).toEqual([]);
    expect(field).toHaveValue('工作');

    fireEvent.change(field, { target: { value: '工作帳號' } });
    fireEvent.keyDown(field, { key: 'Enter' });
    await waitFor(() =>
      expect(updates()).toEqual([
        ['instance.update', expect.objectContaining({ patch: { name: '工作帳號' } })],
      ]),
    );
    unmount();
    connection.dispose();
  });
});

describe('hiding the avatar badge', () => {
  const name = '隱藏頭像標識';

  it('adds and removes only this account', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('prefs.update', { desktopIconAvatarHidden: [ids.personal] });
    const { unmount } = renderWithProviders(<General id={ids.work} />, { connection });
    const toggle = await screen.findByRole('switch', { name });
    expect(toggle).not.toBeChecked();
    const hidden = async () =>
      (await connection.client.call('prefs.get', null)).desktopIconAvatarHidden;

    fireEvent.click(toggle);
    await waitFor(async () => expect(await hidden()).toEqual([ids.personal, ids.work]));
    await waitFor(() => expect(toggle).toBeChecked());
    fireEvent.click(toggle);
    await waitFor(async () => expect(await hidden()).toEqual([ids.personal]));
    unmount();
    connection.dispose();
  });

  it('cannot be changed while avatars are off for all accounts', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('prefs.update', { desktopIconAvatar: false });
    const { unmount } = renderWithProviders(<General id={ids.work} />, { connection });
    const toggle = await screen.findByRole('switch', { name });
    expect(toggle).toBeDisabled();
    expect(toggle).toHaveAccessibleDescription('已在「設定 › 外觀」為所有帳號關閉頭像');
    unmount();
    connection.dispose();
  });
});
