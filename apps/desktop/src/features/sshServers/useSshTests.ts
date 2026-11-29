import { useQueryClient } from '@tanstack/react-query';
import { useCallback } from 'react';
import { create } from 'zustand';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { upsertBy } from '@/ipc/events';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, SshServer, SshTestResult } from '@/ipc/types';

interface TestEntry {
  result: SshTestResult;
  /** The settings tested; a result about other settings is no longer shown. */
  signature: string;
}

interface SshTestState {
  results: Record<string, TestEntry>;
  testing: Record<string, boolean>;
  /** Host keys the person trusted, so the same question is not asked again. */
  accepted: Record<string, string>;
}

/** The last test of each saved server, kept while the app runs, as for proxies. */
export const useSshTestStore = create<SshTestState>(() => ({
  results: {},
  testing: {},
  accepted: {},
}));

export function isHostKeyError(error: ApiError | null | undefined): boolean {
  return error?.code === 'ssh_host_key_unknown' || error?.code === 'ssh_host_key_changed';
}

function signatureOf(server: SshServer): string {
  return JSON.stringify([server.host, server.port, server.user, server.route, server.auth.kind]);
}

export function failedResult(error: unknown): SshTestResult {
  return {
    isOk: false,
    hostKey: null,
    latencyMs: null,
    serverVersion: null,
    system: null,
    error: toApiError(error),
  };
}

/** The last test of `server`, while it still describes the server's settings. */
export function useSshTestResult(server: SshServer): SshTestResult | undefined {
  const entry = useSshTestStore((state) => state.results[server.id]);
  return entry && entry.signature === signatureOf(server) ? entry.result : undefined;
}

export function useIsTestingSsh(id: string): boolean {
  return useSshTestStore((state) => state.testing[id] === true);
}

export function useAcceptedHostKey(id: string): string | null {
  return useSshTestStore((state) => state.accepted[id] ?? null);
}

/** Tests saved servers; a key accepted here becomes the server's trusted key. */
export function useSshTests() {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const test = useCallback(
    async (server: SshServer, acceptHostKey: string | null = null) => {
      const { id } = server;
      useSshTestStore.setState((state) => ({ testing: { ...state.testing, [id]: true } }));
      let result: SshTestResult;
      try {
        result = await client.call('sshServer.test', { server: id, draft: null, acceptHostKey });
      } catch (error) {
        result = failedResult(error);
      }
      useSshTestStore.setState((state) => ({
        results: { ...state.results, [id]: { result, signature: signatureOf(server) } },
        testing: { ...state.testing, [id]: false },
      }));
      return result;
    },
    [client],
  );
  /**
   * Trusts the key a test showed and tests again with it. A test that then fails to sign in
   * (a generated key not on the server yet) keeps no key, so the trust is saved on its own.
   */
  const trust = useCallback(
    async (server: SshServer, key: string) => {
      useSshTestStore.setState((state) => ({ accepted: { ...state.accepted, [server.id]: key } }));
      const result = await test(server, key);
      if (result.isOk || result.hostKey?.key !== key || isHostKeyError(result.error)) return result;
      try {
        const saved = await client.call('sshServer.update', {
          server: server.id,
          name: server.name,
          host: server.host,
          port: server.port,
          user: server.user,
          auth: { kind: 'keep' },
          route: server.route,
          hostKey: key,
          note: server.note,
        });
        queryClient.setQueryData<SshServer[]>(queryKeys.sshServers, (list) =>
          upsertBy(list, saved, (entry) => entry.id),
        );
      } catch (error) {
        useSshTestStore.setState((state) => ({
          results: {
            ...state.results,
            [server.id]: { result: failedResult(error), signature: signatureOf(server) },
          },
        }));
      }
      return result;
    },
    [client, queryClient, test],
  );
  const dismiss = useCallback((id: string) => {
    useSshTestStore.setState((state) => {
      const { [id]: _dismissed, ...results } = state.results;
      return { results };
    });
  }, []);
  return { test, trust, dismiss };
}
