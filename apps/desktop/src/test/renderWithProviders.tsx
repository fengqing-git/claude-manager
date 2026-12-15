import { QueryClientProvider } from '@tanstack/react-query';
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  Outlet,
  RouterProvider,
  useRouter,
} from '@tanstack/react-router';
import { render } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactNode } from 'react';
import { RouterProvider as AriaRouterProvider, I18nProvider } from 'react-aria-components';
import { I18nextProvider } from 'react-i18next';
import { createQueryClient } from '@/app/App';
import { DialogsProvider } from '@/app/DialogsProvider';
import { i18n } from '@/i18n';
import { DaemonProvider } from '@/ipc/DaemonProvider';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { Language } from '@/ipc/types';
import { ToastRegion } from '@/ui/Toast';

export interface RenderOptions {
  /** Where the memory router starts, for components that read the location. */
  path?: string;
  /** A route pattern such as `/accounts/$slot`, for components that read its params. */
  route?: string;
  /** Pages by route pattern, shown at the `<Outlet />` in `ui`, for a flow across pages. */
  pages?: Record<string, () => ReactNode>;
  language?: Language;
  connection?: MockConnection;
}

function Providers({ children }: { children: ReactNode }) {
  const router = useRouter();
  return (
    <AriaRouterProvider
      navigate={(path) => router.history.push(path)}
      useHref={(path) => router.history.createHref(path)}
    >
      <I18nProvider locale="zh-TW">
        <DialogsProvider>
          {children}
          <ToastRegion />
        </DialogsProvider>
      </I18nProvider>
    </AriaRouterProvider>
  );
}

/**
 * Renders `ui` with everything the app provides: a quiet mock daemon (no background
 * activity, no latency), the query cache, i18n, dialogs, toasts, and a memory router.
 */
export function renderWithProviders(ui: ReactNode, options: RenderOptions = {}) {
  void i18n.changeLanguage(options.language ?? 'zh-TW');
  const connection = options.connection ?? createMockConnection({ live: false, latency: 0 });
  const queryClient = createQueryClient();
  const { route, pages = {} } = options;
  const rootRoute = createRootRoute({
    component: () => <Providers>{route ? <Outlet /> : ui}</Providers>,
  });
  const routes = Object.entries(pages).map(([path, page]) =>
    createRoute({ getParentRoute: () => rootRoute, path, component: page }),
  );
  if (route) {
    routes.unshift(
      createRoute({ getParentRoute: () => rootRoute, path: route, component: () => ui }),
    );
  }
  const routeTree = routes.length > 0 ? rootRoute.addChildren(routes) : rootRoute;
  const router = createRouter({
    routeTree,
    history: createMemoryHistory({ initialEntries: [options.path ?? '/'] }),
  });
  const user = userEvent.setup();
  const result = render(
    <I18nextProvider i18n={i18n}>
      <QueryClientProvider client={queryClient}>
        <DaemonProvider client={connection.client} host={connection.host}>
          <RouterProvider router={router} />
        </DaemonProvider>
      </QueryClientProvider>
    </I18nextProvider>,
  );
  const unmount = result.unmount;
  return {
    ...result,
    user,
    router,
    queryClient,
    connection,
    unmount() {
      unmount();
      connection.dispose();
    },
  };
}
