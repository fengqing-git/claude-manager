import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { storeKeys } from '@/features/store/data/storeKeys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { DeveloperSettings } from './developer/DeveloperSettings';
import { PluginSettings } from './frame/PluginSettings';

const CLOSED = { name: '應用商店還沒有對你開放' };

/** The mock reads whether the store is open from the address, as the browser preview does. */
function at(query: string) {
  window.history.replaceState(null, '', `/${query}`);
}

afterEach(() => at(''));

describe('while the store isn’t open to the member', () => {
  it('設定 › 開發者 says so in place of an application it can’t read', async () => {
    at('?store=closed');
    const { queryClient, unmount } = renderWithProviders(<DeveloperSettings />);
    expect(await screen.findByRole('heading', CLOSED)).toBeVisible();
    expect(
      screen.getByText('目前分批開放，你不用做什麼。開放後，就能在這裡申請成為開發者。'),
    ).toBeVisible();
    expect(screen.queryByText('申請成為開發者')).toBeNull();
    expect(screen.queryByText('無法讀取申請狀態')).toBeNull();

    // It opens with the page on screen: the application takes its place.
    const open = { open: true, isAnswered: true, installable: true };
    act(() => queryClient.setQueryData(storeKeys.status, open));
    expect(await screen.findByRole('region', { name: '申請成為開發者' })).toBeVisible();
    expect(screen.queryByRole('heading', CLOSED)).toBeNull();
    unmount();
  });

  it('says nothing of it before the store answered, as right after signing in', async () => {
    // It has said that the member is no developer, and of itself nothing.
    at('?store=unanswered');
    const { queryClient, unmount } = renderWithProviders(<DeveloperSettings />);
    expect(await screen.findByRole('region', { name: '申請成為開發者' })).toBeVisible();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(queryClient.getQueryData(storeKeys.status)).toEqual({ open: false, installable: true });
    expect(screen.queryByRole('heading', CLOSED)).toBeNull();

    const closed = { open: false, isAnswered: true, installable: true };
    act(() => queryClient.setQueryData(storeKeys.status, closed));
    expect(await screen.findByRole('heading', CLOSED)).toBeVisible();
    unmount();

    at('?store=unanswered&plugins=empty');
    const plugins = renderWithProviders(<PluginSettings />);
    expect(await screen.findByText('沒有插件設定')).toBeVisible();
    await waitFor(() => expect(plugins.queryClient.isFetching()).toBe(0));
    expect(screen.queryByRole('heading', CLOSED)).toBeNull();
    plugins.unmount();
  });

  it('設定 › 插件 says so in place of “no plugin settings”', async () => {
    at('?store=closed&plugins=empty');
    const closed = renderWithProviders(<PluginSettings />);
    expect(await screen.findByRole('heading', CLOSED)).toBeVisible();
    expect(screen.getByText(/就能從側邊欄的「應用商店」安裝插件/)).toBeVisible();
    expect(screen.queryByText('沒有插件設定')).toBeNull();
    closed.unmount();

    at('?plugins=empty');
    const open = renderWithProviders(<PluginSettings />);
    expect(await screen.findByText('沒有插件設定')).toBeVisible();
    await waitFor(() => expect(open.queryClient.isFetching()).toBe(0));
    expect(screen.queryByRole('heading', CLOSED)).toBeNull();
    open.unmount();
  });
});
