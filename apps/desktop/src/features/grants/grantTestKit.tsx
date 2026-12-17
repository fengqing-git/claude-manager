import type { QueryClient } from '@tanstack/react-query';
import { waitFor } from '@testing-library/react';
import { expect, vi } from 'vitest';
import type { Methods } from '@/ipc/methods';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { grantKeys } from './useGrants';

export interface SentCall {
  method: string;
  params: unknown;
}

type Call = (method: string, params: unknown) => Promise<unknown>;

type GrantMethod = 'plugin.grants' | 'plugin.grantAnswer' | 'plugin.grantEnd' | 'plugin.grantLog';

/** A quiet mock daemon that remembers what it was asked, and answers in its place where told to. */
export function grantConnection(
  answers: { [M in GrantMethod]?: () => Promise<Methods[M]['result']> } = {},
): { connection: MockConnection; sent: (method: GrantMethod) => unknown[] } {
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client) as Call;
  const calls: SentCall[] = [];
  const answer = (method: string, params: unknown) => {
    calls.push({ method, params });
    const instead = (answers as Record<string, (() => Promise<unknown>) | undefined>)[method];
    return instead ? instead() : original(method, params);
  };
  vi.spyOn(connection.client, 'call').mockImplementation(
    answer as unknown as typeof connection.client.call,
  );
  return {
    connection,
    sent: (method) => calls.filter((call) => call.method === method).map(({ params }) => params),
  };
}

/** Once the first read is in, so that what happens next comes after it, as it does on the wire. */
export async function settled(queryClient: QueryClient): Promise<void> {
  await waitFor(() => {
    expect(queryClient.getQueryData(grantKeys.open)).toBeDefined();
    expect(queryClient.isFetching({ queryKey: grantKeys.open })).toBe(0);
  });
}
