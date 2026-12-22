import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { setStartWith } from '@/app/uiPreferences';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { describeError } from '@/i18n/errorText';
import { createMockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';

/** The account's page, after a start that could not find out where its proxy comes out. */
async function openFailedPage() {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.placeUnknown(4);
  setStartWith(ids.research, 'terminal');
  const call = vi.spyOn(connection.client, 'call');
  function Page() {
    const view = useInstanceById(ids.research);
    return view && <TerminalArea view={view} />;
  }
  const page = renderWithProviders(<Page />, { connection });
  await screen.findByRole('button', { name: '再試一次' });
  return { ...page, call };
}

const START = ['instance.start', { instance: ids.research, wait: false }] as const;

afterEach(() => setStartWith(ids.research, undefined));

describe('an account that can’t start because nobody knows where its proxy comes out', () => {
  it('says so in the background service’s words', async () => {
    const { unmount } = await openFailedPage();
    const { title, hint } = describeError(
      { code: 'proxy_location_unknown', message: '', params: { proxy: 'Taipei' } },
      'zh-TW',
    );
    expect(screen.getByText(`${title}。${hint}`)).toBeVisible();
    unmount();
  });

  it('tries again, saying what it waits for', async () => {
    const { user, call, unmount } = await openFailedPage();
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    await waitFor(() => expect(call).toHaveBeenCalledWith(...START));
    expect(
      await screen.findByText('等代理連上，確認它的位置，用來定這個帳號的時區'),
    ).toBeInTheDocument();
    unmount();
  });

  it('opens at the time zone, and starts as soon as one is chosen', async () => {
    const { user, connection, call, unmount } = await openFailedPage();
    await user.click(screen.getByRole('button', { name: '自己選時區' }));
    const settings = await screen.findByRole('dialog', { name: /Research/ });
    const timezone = within(settings).getByRole('combobox', { name: '時區' });
    await waitFor(() => expect(timezone).toHaveFocus());
    expect(timezone).toHaveValue('');

    await user.type(timezone, 'Taipei');
    await user.click(await screen.findByRole('option', { name: 'Asia/Taipei' }));
    await user.click(within(settings).getByRole('button', { name: '套用' }));
    await user.click(await within(settings).findByRole('button', { name: '啟動' }));
    await waitFor(() => expect(call).toHaveBeenCalledWith(...START));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const { instance } = await connection.client.call('instance.get', { instance: ids.research });
    expect(instance).toMatchObject({
      environment: { timezone: 'Asia/Taipei' },
      followProxyRegion: false,
    });
    unmount();
  }, 20_000);
});
