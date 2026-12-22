import type { CrewLanding } from '@/ipc/types';

/** Blocked by what the person set aside: nothing asks them about it (`crew.dismissLanding`). */
export function isSetAside(landing: CrewLanding | undefined): boolean {
  return landing?.state === 'blocked' && landing.dismissed !== undefined;
}
