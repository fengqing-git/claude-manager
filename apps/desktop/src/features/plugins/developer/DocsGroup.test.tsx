import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import type { DevStatus, Language } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { DeveloperSettings } from './DeveloperSettings';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

interface Setup {
  /** The mock reads who the person is to the store from the address, as the preview does. */
  query?: string;
  isSignedOut?: boolean;
  language?: Language;
  /** Answers `plugin.devStatus` in the mock's place. */
  status?: () => Promise<DevStatus>;
}

function setup({ query = '', isSignedOut = false, language, status }: Setup = {}) {
  window.history.replaceState(null, '', `/${query}`);
  const connection = createMockConnection({ live: false, latency: 0 });
  if (isSignedOut) connection.scenarios.auth('signedOut');
  if (status) {
    const original = connection.client.call.bind(connection.client) as Call;
    const answer: Call = (method, params) =>
      method === 'plugin.devStatus' ? status() : original(method, params);
    vi.spyOn(connection.client, 'call').mockImplementation(answer as typeof connection.client.call);
  }
  const opened = vi.spyOn(connection.host, 'openExternal').mockResolvedValue();
  return { ...renderWithProviders(<DeveloperSettings />, { connection, language }), opened };
}

const docs = () => screen.getByRole('link', { name: /^在瀏覽器開啟開發文件：/ });

afterEach(() => {
  window.history.replaceState(null, '', '/');
});

describe('開發文件', () => {
  it.each([
    {
      language: 'zh-TW',
      name: '在瀏覽器開啟開發文件：cmc.moe/zh-hant/developers',
      url: 'https://cmc.moe/zh-hant/developers/',
    },
    {
      language: 'zh-CN',
      name: '在浏览器中打开开发文档：cmc.moe/zh-hans/developers',
      url: 'https://cmc.moe/zh-hans/developers/',
    },
    {
      language: 'en',
      name: 'Open Developer docs in the browser: cmc.moe/en/developers',
      url: 'https://cmc.moe/en/developers/',
    },
    {
      language: 'ja',
      name: '開発者向けドキュメントをブラウザで開く：cmc.moe/ja/developers',
      url: 'https://cmc.moe/ja/developers/',
    },
  ] as const)('opens in the browser in $language', async ({ language, name, url }) => {
    const { user, opened, unmount } = setup({ language });
    await user.click(await screen.findByRole('link', { name }));
    expect(opened.mock.calls).toEqual([[url]]);
    unmount();
  });

  it.each([
    { who: 'someone signed out', isSignedOut: true, shown: '登入會員後才能使用' },
    { who: 'a member who is no developer', shown: '申請成為開發者' },
    {
      who: 'a developer with developer mode off',
      query: '?dev=off',
      shown: '從資料夾載入的插件沒有經過審核，只載入你信得過的程式碼。',
    },
    { who: 'a suspended developer', query: '?dev=suspended', shown: '開發者資格已被暫停' },
  ])('is there for $who', async ({ shown, ...how }) => {
    const { unmount } = setup(how);
    await screen.findAllByText(shown);
    expect(docs()).toBeVisible();
    unmount();
  });

  it('is there before the background service says who the person is, and when it can’t', async () => {
    const asking = setup({ status: () => new Promise(() => {}) });
    await screen.findByText('開發者模式');
    expect(docs()).toBeVisible();
    asking.unmount();

    const failure = new DaemonError(apiError('internal', 'disk full'));
    const failed = setup({ status: () => Promise.reject(failure) });
    await screen.findByText('無法讀取開發者模式的狀態');
    expect(docs()).toBeVisible();
    failed.unmount();
  });
});
