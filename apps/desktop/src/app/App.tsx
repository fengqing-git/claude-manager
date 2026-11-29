import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { RouterProvider } from '@tanstack/react-router';
import { useEffect, useState } from 'react';
import { I18nextProvider } from 'react-i18next';
import { i18n } from '@/i18n';
import type { Connection } from '@/ipc/client';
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

export function App({ connection }: { connection: Connection }) {
  const [queryClient] = useState(createQueryClient);
  const [router] = useState(createAppRouter);
  useEffect(() => {
    const timer = window.setTimeout(preloadPages, 300);
    return () => window.clearTimeout(timer);
  }, []);
  return (
    <I18nextProvider i18n={i18n}>
      <QueryClientProvider client={queryClient}>
        <DaemonProvider client={connection.client} host={connection.host}>
          <RouterProvider router={router} />
        </DaemonProvider>
      </QueryClientProvider>
    </I18nextProvider>
  );
}
