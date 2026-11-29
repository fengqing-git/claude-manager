import { useSyncExternalStore } from 'react';
import type { InstanceId } from '@/ipc/types';
import type { DesktopStatuses } from '../desktop/desktopStatuses';
import { desktopInUse } from './startSides';

// What this window remembers of the person's choices; it starts empty with each window.
// - accounts started on one side through the choice, so the workspace can tell a first-timer
//   why one side at a time;
// - accounts the person chose to use from both sides while 桌面版 runs: neither the workspace
//   nor a new tab asks again until that 桌面版 closes or fails.
const chosen = new Set<InstanceId>();
const bothChosen = new Map<InstanceId, () => void>();
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function notify(): void {
  for (const listener of [...listeners]) listener();
}

export function rememberStartChosen(instance: InstanceId): void {
  if (chosen.has(instance)) return;
  chosen.add(instance);
  notify();
}

export function useStartChosen(instance: InstanceId): boolean {
  return useSyncExternalStore(
    subscribe,
    () => chosen.has(instance),
    () => false,
  );
}

/** The person keeps both sides of the account while its 桌面版 runs, until it closes. */
export function rememberBothChosen(store: DesktopStatuses, instance: InstanceId): void {
  if (bothChosen.has(instance) || !desktopInUse(store.get(instance))) return;
  const stop = store.subscribe(() => {
    if (!desktopInUse(store.get(instance))) forgetBothChosen(instance);
  });
  bothChosen.set(instance, stop);
  notify();
}

function forgetBothChosen(instance: InstanceId): void {
  const stop = bothChosen.get(instance);
  if (!stop) return;
  bothChosen.delete(instance);
  stop();
  notify();
}

export function hasChosenBoth(instance: InstanceId): boolean {
  return bothChosen.has(instance);
}

export function useChosenBoth(instance: InstanceId): boolean {
  return useSyncExternalStore(
    subscribe,
    () => bothChosen.has(instance),
    () => false,
  );
}

/** Tests start each case as a new window would. */
export function forgetStartMemory(): void {
  chosen.clear();
  for (const instance of [...bothChosen.keys()]) forgetBothChosen(instance);
  notify();
}
