import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { HOME } from '@/ipc/mock/fixtures';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { type DialogsContextValue, useDialogs } from './dialogs';

let dialogs: DialogsContextValue;

function Page() {
  dialogs = useDialogs();
  return <main />;
}

const PATH = `${HOME}/Projects/site`;
const OTHER = '要把 Claude Manager 移到「應用程式」資料夾嗎？';

async function shareFolder(connection = createMockConnection({ live: false, latency: 0 })) {
  const onEnd = vi.fn();
  const view = renderWithProviders(<Page />, { connection });
  await screen.findByRole('main');
  act(() => dialogs.open({ kind: 'shareFolder', path: PATH, instanceIds: [ids.work], onEnd }));
  const sheet = await screen.findByRole('dialog', { name: '共用資料夾' });
  return { ...view, sheet, onEnd };
}

describe('the one dialog open at a time', () => {
  it.each([
    ['another opens in its place', () => dialogs.open({ kind: 'moveToApplications' })],
    ['something else closes it, as the sign-in screen does', () => dialogs.close()],
  ])('tells who waits for it that it ended without, once, when %s', async (_, leave) => {
    const { onEnd, unmount } = await shareFolder();
    expect(onEnd).not.toHaveBeenCalled();
    act(leave);
    expect(onEnd).toHaveBeenCalledExactlyOnceWith(null);
    act(() => dialogs.open({ kind: 'moveToApplications' }));
    expect(onEnd).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('says it once when the person puts it away', async () => {
    const { user, sheet, onEnd, unmount } = await shareFolder();
    await user.click(within(sheet).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(sheet).not.toBeInTheDocument());
    act(() => dialogs.open({ kind: 'moveToApplications' }));
    expect(onEnd).toHaveBeenCalledExactlyOnceWith(null);
    unmount();
  });

  it('stays when the one it took the place of is done only now', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = connection.client.call.bind(connection.client);
    let share = () => {};
    const isLet = new Promise<void>((resolve) => {
      share = resolve;
    });
    vi.spyOn(connection.client, 'call').mockImplementation(async (method, params) => {
      if (method === 'folder.add') await isLet;
      return call(method, params as never);
    });
    const { user, sheet, unmount } = await shareFolder(connection);
    await user.click(within(sheet).getByRole('button', { name: '共用' }));
    act(() => dialogs.open({ kind: 'moveToApplications' }));
    const other = await screen.findByRole('alertdialog', { name: OTHER });
    share();
    expect(await screen.findByText('已共用「site」給 Work。')).toBeInTheDocument();
    expect(other).toBeVisible();
    unmount();
  });
});
