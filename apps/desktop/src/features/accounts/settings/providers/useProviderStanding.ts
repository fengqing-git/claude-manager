import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { AGY, canSignIn } from '@/features/agyAccount/agyModel';
import { awaitsCodexSignIn, codexStage } from '@/features/codexAccount/codexModel';
import { useAuthorizations } from '@/features/engines/authorizations';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { InstanceId, InstanceView, Provider } from '@/ipc/types';
import { type ProviderStanding, providerStanding } from './providerStanding';

/** What has the background service look again at who is signed in, and when there is an answer. */
const READS: Record<
  Provider,
  {
    look: (client: DaemonClient, instance: InstanceId) => Promise<unknown>;
    canTell: (view: InstanceView) => boolean;
  }
> = {
  claude: {
    look: (client, instance) => client.call('engine.refresh', { instance }),
    canTell: () => true,
  },
  codex: {
    look: (client, instance) => client.call('codex.refresh', { instance }),
    canTell: (view) => awaitsCodexSignIn(view) || codexStage(view) === 'signedIn',
  },
  antigravity: {
    look: (client, instance) => client.call('provider.refresh', { instance, provider: AGY }),
    canTell: canSignIn,
  },
};

/**
 * Has the background service look at who is signed in to one agent of a running account, once for
 * the place on screen that says so: somebody may have signed in or out in a terminal inside Linux.
 */
export function useFreshSignIn(view: InstanceView, provider: Provider): void {
  const client = useDaemon();
  const { id } = view.instance;
  const { look, canTell } = READS[provider];
  const isReadable = view.status.state.kind === 'running' && canTell(view);
  useEffect(() => {
    if (isReadable) void look(client, id).catch(() => {});
  }, [client, id, look, isReadable]);
}

/** How one agent of the account stands, as it changes. */
export function useProviderStanding(view: InstanceView, provider: Provider): ProviderStanding {
  const { t } = useTranslation();
  const authorizations = useAuthorizations();
  return providerStanding(t, { view, authorizations }, provider);
}
