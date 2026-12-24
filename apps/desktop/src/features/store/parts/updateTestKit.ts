import { act, fireEvent } from '@testing-library/react';
import { expect, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import type { MockConnection } from '@/ipc/mock';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

/** An update asked for goes on until `finish`, or until it is stopped. */
export function holdUpdates({ client }: MockConnection): { finish: () => void } {
  const call = client.call.bind(client) as Call;
  let finish = () => {};
  let stop = () => {};
  vi.spyOn(client, 'call').mockImplementation(((method: MethodName, params: unknown) => {
    if (method === 'plugin.cancel') stop();
    if (method !== 'plugin.update') return call(method, params);
    return new Promise<unknown>((resolve, reject) => {
      finish = () => void call(method, params).then(resolve, reject);
      stop = () => reject(new DaemonError(apiError('cancelled', 'stopped')));
    });
  }) as typeof client.call);
  return { finish: () => act(() => finish()) };
}

/** Lets fake time go by. */
export const pass = (milliseconds: number) => act(() => vi.advanceTimersByTimeAsync(milliseconds));

/** The time between two quick presses, which goes by after each one here. */
const BETWEEN_MS = 150;

/** Presses `key` on `target`, which has to have the keyboard. */
export async function pressKey(target: Element, key: string): Promise<void> {
  expect(target).toHaveFocus();
  const isKept = !fireEvent.keyDown(target, { key });
  // A browser follows a link as Return goes down, unless the key was kept from it.
  if (!isKept && key === 'Enter' && target.matches('a[href]')) fireEvent.click(target);
  fireEvent.keyUp(target, { key });
  await pass(BETWEEN_MS);
}

async function click(target: Element): Promise<void> {
  const mouse = { button: 0, detail: 1, pointerType: 'mouse', pressure: 0.5 };
  fireEvent.pointerDown(target, mouse);
  fireEvent.pointerUp(target, mouse);
  fireEvent.click(target, mouse);
  await pass(BETWEEN_MS);
}

/** Each way to press a button. */
export const PRESSES = [
  { by: 'Enter', press: (target: Element) => pressKey(target, 'Enter') },
  { by: 'the space bar', press: (target: Element) => pressKey(target, ' ') },
  { by: 'the mouse', press: click },
];
