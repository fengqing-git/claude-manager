import { type HTMLAttributes, useCallback, useEffect, useRef, useState } from 'react';
import { canReadEngines } from '@/features/engines/useFreshEngines';
import { canAskQuota } from '@/features/quota/useFreshQuota';
import type { InstanceId, InstanceView } from '@/ipc/types';

/** Long enough that a pointer on its way across the list stops at nobody. */
const SETTLE_MS = 400;

/** What the row of an account says of whoever points at it or has the keyboard in it. */
export type LookingProps = Pick<
  HTMLAttributes<HTMLElement>,
  'onPointerEnter' | 'onPointerLeave' | 'onFocus' | 'onBlur'
>;

/**
 * The one account of a list whose quota is worth asking for, and the one whose Claude's sign-ins
 * are worth reading: the one somebody looks at, or the only one there is to ask. Never two of
 * either, however many are on screen.
 */
export function useAccountInFront(views: readonly InstanceView[]): {
  quota: InstanceView | null;
  engines: InstanceView | null;
  lookingProps: (id: InstanceId) => LookingProps;
} {
  const [looked, setLooked] = useState<InstanceId | null>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const lookingProps = useCallback((id: InstanceId): LookingProps => {
    const settle = (next: InstanceId | null) => () => {
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setLooked(next), SETTLE_MS);
    };
    const look = settle(id);
    const leave = settle(null);
    return { onPointerEnter: look, onPointerLeave: leave, onFocus: look, onBlur: leave };
  }, []);
  const inFront = (canAsk: (view: InstanceView) => boolean) => {
    const asked = views.filter(canAsk);
    const only = asked.length === 1 ? asked[0] : undefined;
    return asked.find(({ instance }) => instance.id === looked) ?? only ?? null;
  };
  return { quota: inFront(canAskQuota), engines: inFront(canReadEngines), lookingProps };
}
