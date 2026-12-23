import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { RouterProvider } from '@tanstack/react-router';
import { useEffect, useState } from 'react';
import { I18nextProvider } from 'react-i18next';
import { linkedConnection } from '@/features/linkedWindow/linkedConnection';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { i18n } from '@/i18n';
import type { Connection, LinkedWindowInfo } from '@/ipc/client';
import { DaemonProvider } from '@/ipc/DaemonProvider';
import { createAppRouter, preloadPages } from './router';

export function createQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      // Daemon events keep the cache current; nothing goes stale on its own.
      queries: {
        staleTime: Number.POSITIVE_INFINITY,
        gcTime: Number.POSITIVE_INFINITY,
        retry: 1,
        refetchOnWindowFocus: false,
        refetchOnReconnect: false,
      },
      mutations: { retry: false },
    },
  });
}

export interface AppProps {
  connection: Connection;
  /** The window shows another computer, which `connection` leads to. */
  linked?: LinkedWindowInfo | null;
}

export function App({ connection, linked = null }: AppProps) {
  const [{ client, host }] = useState(() =>
    linked ? linkedConnection(connection, linked) : connection,
  );
  const [queryClient] = useState(createQueryClient);
  const [router] = useState(() => createAppRouter({ isLinked: linked !== null }));
  useEffect(() => {
    const timer = window.setTimeout(preloadPages, 300);
    return () => window.clearTimeout(timer);
  }, []);
  return (
    <I18nextProvider i18n={i18n}>
      <QueryClientProvider client={queryClient}>
        <DaemonProvider client={client} host={host}>
          <LinkedWindowProvider value={linked}>
            <RouterProvider router={router} />
          </LinkedWindowProvider>
        </DaemonProvider>
      </QueryClientProvider>
    </I18nextProvider>
  );
}
