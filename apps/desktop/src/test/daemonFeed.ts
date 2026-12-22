import { act } from '@testing-library/react';
import type { MockConnection } from '@/ipc/mock';
import type { DaemonEvent, InstanceStatus, InstanceView } from '@/ipc/types';

/** Lets a test send events to the app as if the background service had sent them. */
export function daemonFeed({ client }: Pick<MockConnection, 'client'>) {
  const listeners = new Set<(event: DaemonEvent) => void>();
  const subscribe = client.subscribe.bind(client);
  let arrived = () => {};
  /** The app has its first snapshot, which would undo what is sent before it. */
  const ready = new Promise<void>((resolve) => {
    arrived = resolve;
  });
  client.subscribe = (listener) => {
    listeners.add(listener);
    const stop = subscribe((event) => {
      listener(event);
      if (event.event === 'snapshot') arrived();
    });
    return () => {
      listeners.delete(listener);
      stop();
    };
  };
  const send = (event: DaemonEvent) =>
    act(() => {
      for (const listener of [...listeners]) listener(event);
    });
  return {
    ready,
    send,
    /** An account's status as it was in `view`, changed by `patch`. */
    status: ({ instance, status }: InstanceView, patch: Partial<InstanceStatus>) =>
      send({
        event: 'instance.status',
        data: { instance: instance.id, status: { ...status, ...patch } },
      }),
  };
}
