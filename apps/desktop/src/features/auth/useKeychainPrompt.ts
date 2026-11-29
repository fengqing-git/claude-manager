import { useState } from 'react';
import { useConnection } from '@/ipc/DaemonProvider';
import type { AuthGateState } from './useAuthGate';

/**
 * Whether the gate shows the keychain panel in place of its spinner or error: while macOS asks
 * whether the background service may read the keychain, and once that is allowed, until the
 * sign-in status is read again, so neither the error the wait left nor a blank window flashes by.
 */
export function useKeychainPrompt(gate: AuthGateState): boolean {
  const { connection } = useConnection();
  const [previous, setPrevious] = useState(connection);
  // The error the wait left, if any, from the moment access was allowed.
  const [leftover, setLeftover] = useState<{ error: AuthGateState['error'] } | null>(null);
  if (connection !== previous) {
    setPrevious(connection);
    setLeftover(
      previous === 'waitingForKeychain' && connection === 'connected'
        ? { error: gate.error }
        : null,
    );
  }
  // Reading the status again clears the old error; a new one failed for a reason of its own.
  const isOver =
    leftover !== null &&
    (gate.status !== undefined || (gate.error !== null && gate.error !== leftover.error));
  if (isOver) setLeftover(null);
  return connection === 'waitingForKeychain' || (leftover !== null && !isOver);
}
