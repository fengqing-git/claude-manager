import { QueryClientProvider } from '@tanstack/react-query';
import {
  type AnyRoute,
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  Outlet,
  RouterProvider,
} from '@tanstack/react-router';
import { error as logError } from '@tauri-apps/plugin-log';
import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createRoot } from 'react-dom/client';
import { I18nextProvider } from 'react-i18next';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import { DaemonProvider } from '@/ipc/DaemonProvider';
import { createMockConnection } from '@/ipc/mock';
import { renderErrorOptions } from '@/lib/renderErrors';
import { pretendPlatform } from '@/test/fixtures';
import { createQueryClient } from './App';
import { AppErrorPage, AppErrorWindow, windowReload } from './AppErrorPage';
import { RootLayout } from './RootLayout';
import { createAppRouter } from './router';

vi.mock('@tauri-apps/plugin-log', () => ({ error: vi.fn(async () => {}) }));
vi.mock('@/lib/platform', async (original) => ({
  ...(await original<typeof import('@/lib/platform')>()),
  detectHost: vi.fn(() => 'tauri'),
}));

let broken = true;
let thrown = 0;

const RELOAD_NOTE = '重新載入會結束這個視窗裡開著的終端機，正在執行的指令也會停止。';

/** A page that fails to draw while `broken`, each time with words of its own. */
function Broken() {
  if (broken) throw new Error(`the page broke (${++thrown})`);
  return <p>The page is back</p>;
}

/** What holds the pages, as AppLayout does: a sidebar beside them. */
function Shell() {
  return (
    <div>
      <nav aria-label="Sidebar">Accounts</nav>
      <Outlet />
    </div>
  );
}

const unmounts: Array<() => void> = [];

/** The app's providers and a router with the app's error pages, on a root as main.tsx makes it. */
function show(rootRoute: AnyRoute) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const router = createRouter({
    routeTree: rootRoute,
    history: createMemoryHistory({ initialEntries: ['/'] }),
    defaultErrorComponent: AppErrorPage,
  });
  const container = document.body.appendChild(document.createElement('div'));
  const root = createRoot(container, renderErrorOptions({ toGuiLog: true }));
  act(() =>
    root.render(
      <I18nextProvider i18n={i18n}>
        <QueryClientProvider client={createQueryClient()}>
          <DaemonProvider client={connection.client} host={connection.host}>
            <RouterProvider router={router} />
          </DaemonProvider>
        </QueryClientProvider>
      </I18nextProvider>,
    ),
  );
  unmounts.push(() => {
    act(() => root.unmount());
    container.remove();
    connection.dispose();
  });
  return { connection, user: userEvent.setup() };
}

function pageThatBreaks() {
  const rootRoute = createRootRoute({ component: RootLayout, errorComponent: AppErrorWindow });
  const shell = createRoute({ getParentRoute: () => rootRoute, id: 'shell', component: Shell });
  const page = createRoute({ getParentRoute: () => shell, path: '/', component: Broken });
  return rootRoute.addChildren([shell.addChildren([page])]);
}

beforeEach(() => {
  broken = true;
  void i18n.changeLanguage('zh-TW');
  vi.mocked(logError).mockClear();
  // React's and the router's words on each caught error would only crowd the output.
  vi.spyOn(console, 'error').mockImplementation(() => {});
  vi.spyOn(console, 'warn').mockImplementation(() => {});
});

afterEach(() => {
  for (const unmount of unmounts.splice(0)) unmount();
});

describe('a page that fails to draw', () => {
  it('gives way to the app’s own error page in its place: the sidebar and window buttons stay', async () => {
    pretendPlatform('windows');
    show(pageThatBreaks());
    const title = await screen.findByRole('heading', { level: 1, name: '這一頁出了問題' });
    expect(screen.getByRole('navigation', { name: 'Sidebar' })).toBeVisible();
    expect(screen.getByRole('button', { name: '最小化' })).toBeVisible();
    expect(screen.queryByText('Something went wrong!')).toBeNull();
    // The words of the error wait behind their disclosure.
    expect(screen.getByRole('button', { name: '錯誤詳情' })).toHaveAttribute(
      'aria-expanded',
      'false',
    );
    await waitFor(() => expect(title).toHaveFocus());
  });

  it('writes one entry to gui.log with the components it came from', async () => {
    show(pageThatBreaks());
    await screen.findByRole('heading', { name: '這一頁出了問題' });
    await waitFor(() => expect(logError).toHaveBeenCalled());
    const entries = vi.mocked(logError).mock.calls.map(([entry]) => entry);
    expect(entries).toHaveLength(1);
    expect(entries[0]).toMatch(/^render error \(caught\) at \/: Error: the page broke/);
    expect(entries[0]).toMatch(/components:\n\s+at Broken\b/);
  });

  it('reloads the window, or tries the page again', async () => {
    const reload = vi.spyOn(windowReload, 'run').mockImplementation(() => {});
    const { user } = show(pageThatBreaks());
    await user.click(await screen.findByRole('button', { name: '重新載入' }));
    expect(reload).toHaveBeenCalledTimes(1);
    broken = false;
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    expect(await screen.findByText('The page is back')).toBeVisible();
  });

  it('offers to try again first: reloading, which ends the window’s terminals, says so', async () => {
    show(pageThatBreaks());
    const retry = await screen.findByRole('button', { name: '再試一次' });
    const reload = screen.getByRole('button', { name: '重新載入' });
    expect(retry).toHaveAttribute('data-variant', 'primary');
    expect(reload).toHaveAttribute('data-variant', 'secondary');
    expect(reload).toHaveAccessibleDescription(RELOAD_NOTE);
  });

  it('copies what went wrong, with the components it came from', async () => {
    const { connection, user } = show(pageThatBreaks());
    const copy = vi.spyOn(connection.host, 'copyText');
    await user.click(await screen.findByRole('button', { name: '複製錯誤訊息' }));
    expect(copy).toHaveBeenCalledTimes(1);
    const text = copy.mock.calls[0]?.[0] ?? '';
    expect(text).toMatch(/^Claude Manager \S+ · \/\n\nError: the page broke/);
    expect(text).toMatch(/components:\n\s+at Broken\b/);
    expect(await screen.findByRole('button', { name: '已複製' })).toBeVisible();
  });
});

describe('what holds every page failing to draw', () => {
  it('takes the whole window, with Windows’ buttons of its own', async () => {
    pretendPlatform('windows');
    show(createRootRoute({ component: Broken, errorComponent: AppErrorWindow }));
    const page = await screen.findByRole('main');
    expect(within(page).getByRole('heading', { name: 'Claude Manager 出了問題' })).toBeVisible();
    expect(screen.getAllByRole('button', { name: '最小化' })).toHaveLength(1);
    expect(screen.getByRole('button', { name: '關閉' })).toBeVisible();
  });

  it('offers to try again first there too, which brings the window back once it draws', async () => {
    const { user } = show(createRootRoute({ component: Broken, errorComponent: AppErrorWindow }));
    const retry = await screen.findByRole('button', { name: '再試一次' });
    const reload = screen.getByRole('button', { name: '重新載入' });
    expect(retry).toHaveAttribute('data-variant', 'primary');
    expect(reload).toHaveAccessibleDescription(RELOAD_NOTE);
    broken = false;
    await user.click(retry);
    expect(await screen.findByText('The page is back')).toBeVisible();
  });

  it('has no window buttons of its own on a Mac, where the system draws them', async () => {
    pretendPlatform('mac');
    show(createRootRoute({ component: Broken, errorComponent: AppErrorWindow }));
    await screen.findByRole('heading', { name: 'Claude Manager 出了問題' });
    expect(screen.queryByRole('button', { name: '最小化' })).toBeNull();
  });
});

it('is what the app’s router shows for every page, and for the whole window', () => {
  const router = createAppRouter();
  expect(router.options.defaultErrorComponent).toBe(AppErrorPage);
  expect(router.routeTree.options.errorComponent).toBe(AppErrorWindow);
});
