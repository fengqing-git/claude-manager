// What the page on screen says by itself, so that no toast has to: a conversation that waits for a
// sign-in asks about it, where the answer goes on with it, and wherever somebody signs in also
// says how that ended.
import { useLayoutEffect } from 'react';
import { create } from 'zustand';
import type { InstanceId } from '@/ipc/types';

interface InPlace {
  /** The accounts conversations ask about, once for each that does. */
  asks: readonly InstanceId[];
  /** The accounts somebody signs in to, once for each place it is done in. */
  signIns: readonly InstanceId[];
}

const useInPlaceStore = create<InPlace>()(() => ({ asks: [], signIns: [] }));

const without = (list: readonly InstanceId[], instance: InstanceId) =>
  list.toSpliced(list.indexOf(instance), 1);

/** This part of the page asks about `instance` itself while `isAsking`. */
export function useAskInPlace(instance: InstanceId, isAsking: boolean): void {
  useLayoutEffect(() => {
    if (!isAsking) return;
    useInPlaceStore.setState(({ asks }) => ({ asks: [...asks, instance] }));
    return () => useInPlaceStore.setState(({ asks }) => ({ asks: without(asks, instance) }));
  }, [instance, isAsking]);
}

/** Somebody signs in to `instance` right here while `isSigningIn`, or reads how it went wrong. */
export function useSignInPlace(instance: InstanceId, isSigningIn: boolean): void {
  useLayoutEffect(() => {
    if (!isSigningIn) return;
    useInPlaceStore.setState(({ signIns }) => ({ signIns: [...signIns, instance] }));
    return () =>
      useInPlaceStore.setState(({ signIns }) => ({ signIns: without(signIns, instance) }));
  }, [instance, isSigningIn]);
}

export function useInPlace(): InPlace {
  return useInPlaceStore();
}
