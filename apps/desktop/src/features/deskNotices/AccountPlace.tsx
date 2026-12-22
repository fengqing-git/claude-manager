import { useEngineFix } from '@/features/crew/useEngineFix';
import { CLAUDE_ENGINES, enginesOf, needOf, resolveEngine } from '@/features/engines/engineModel';
import type { ClaudeEngine, InstanceId, InstanceView } from '@/ipc/types';
import { useAccountPage } from './useAccountPage';
import { useOnce } from './useOnce';

/** The sign-in of the account that waits for somebody: the one it works with first. */
export function signInWaiting({ instance, status }: InstanceView): ClaudeEngine | null {
  const engines = enginesOf(status);
  const inUse = resolveEngine(engines, undefined, instance.engine);
  if (needOf(engines, inUse)) return inUse;
  return CLAUDE_ENGINES.find((engine) => engines[engine].state === 'ended') ?? null;
}

function SignIn({ view }: { view: InstanceView }) {
  const engine = signInWaiting(view);
  const fix = useEngineFix(view, engine ?? 'cli');
  useOnce(() => {
    if (engine) fix?.run();
  });
  return null;
}

/** An account's page, and signing in again there when that is what it waits for. */
export function AccountPlace({ instance }: { instance: InstanceId }) {
  const view = useAccountPage(instance);
  return view ? <SignIn view={view} /> : null;
}
