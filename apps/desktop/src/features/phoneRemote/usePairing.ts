import { useCallback, useEffect, useRef, useState } from 'react';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError, PairingView } from '@/ipc/types';
import { type PresenceProblem, presenceProblem } from './presence';

export type PairingRequest = Extract<PairingView, { state: 'requested' }>;

/**
 * Where adding a phone stands in the sheet. Only `waiting` holds the QR text: it goes as soon as
 * a phone uses it, it runs out, or the sheet closes.
 */
export type PairingStage =
  /** `remote.pairBegin` under way: the system verifies the person first, then the code comes. */
  | { kind: 'starting' }
  /** The system's verification let nothing through: no code was made, and 「再試一次」 asks again. */
  | { kind: 'verifyFailed'; problem: PresenceProblem }
  | { kind: 'beginFailed'; error: ApiError }
  /** The daemon refused with `phone_limit_reached`: this computer has `limit` phones. */
  | { kind: 'limit'; limit: number }
  | { kind: 'waiting'; qr: string; expiresAt: number }
  | { kind: 'qrExpired' }
  /**
   * `isAllowing` while the daemon adds it, which asks the system nothing more: it verified the
   * person before the code. `problem` should the daemon still refuse with a presence error, and
   * the phone still asks.
   */
  | {
      kind: 'requested';
      request: PairingRequest;
      isAllowing: boolean;
      problem?: PresenceProblem;
    }
  | { kind: 'timedOut' }
  | { kind: 'conflict' }
  /** The phone that asked gave its request up; a fresh QR code starts over. */
  | { kind: 'withdrawn' }
  | { kind: 'declined' }
  | { kind: 'allowFailed'; name: string; error: ApiError }
  /** `isUnverified`: the computer had nothing to verify with, so 「允許」 alone added it. */
  | { kind: 'paired'; name: string; isUnverified: boolean };

/** What a `remote.pairing` event means for the sheet as it stands. */
function after(stage: PairingStage, view: PairingView): PairingStage {
  // Before a code is out, an event can only be about a pairing this one replaces.
  if (stage.kind === 'starting' || stage.kind === 'verifyFailed') return stage;
  switch (view.state) {
    case 'waiting':
      // The QR text comes with `remote.pairBegin`'s answer, never with an event.
      return stage;
    case 'requested':
      return stage.kind === 'requested'
        ? stage
        : { kind: 'requested', request: view, isAllowing: false };
    case 'paired':
      return { kind: 'paired', name: view.name, isUnverified: view.isUnverified === true };
    case 'refused':
      // Allowing that fails says why through its own answer.
      if (stage.kind === 'requested' && stage.isAllowing) return stage;
      return stage.kind === 'allowFailed' ? stage : { kind: 'declined' };
    case 'expired':
      if (stage.kind === 'waiting') return { kind: 'qrExpired' };
      return stage.kind === 'requested' ? { kind: 'timedOut' } : stage;
    case 'conflict':
      return { kind: 'conflict' };
    case 'withdrawn':
      return { kind: 'withdrawn' };
  }
}

/**
 * Adding a phone, from the QR code to the answer. A pairing that already has a phone asking
 * (opened from the menu bar) starts there; otherwise a fresh QR code is asked for, which the
 * daemon makes once the system verified the person (up to a minute). Leaving ends the pairing,
 * which refuses a phone still waiting or gives up a code still being verified for.
 */
export function usePairing(initial: PairingView | undefined) {
  const client = useDaemon();
  const [stage, setStage] = useState<PairingStage>(() =>
    initial?.state === 'requested'
      ? { kind: 'requested', request: initial, isAllowing: false }
      : { kind: 'starting' },
  );
  const generation = useRef(0);
  const opensOnRequest = useRef(initial?.state === 'requested');

  const begin = useCallback(async () => {
    const current = ++generation.current;
    setStage({ kind: 'starting' });
    try {
      const { qr, expiresAt } = await client.call('remote.pairBegin', null);
      if (generation.current !== current) return;
      setStage({ kind: 'waiting', qr, expiresAt: Date.parse(expiresAt) });
    } catch (error) {
      if (generation.current !== current) return;
      const apiError = toApiError(error);
      const problem = presenceProblem(apiError);
      const limit = Number(apiError.params?.limit);
      setStage(
        problem
          ? { kind: 'verifyFailed', problem }
          : apiError.code === 'phone_limit_reached' && Number.isInteger(limit) && limit > 0
            ? { kind: 'limit', limit }
            : { kind: 'beginFailed', error: apiError },
      );
    }
  }, [client]);

  // Started a tick late and ended at once, so a remount in development asks for one code only.
  useEffect(() => {
    let hasBegun = false;
    const start = window.setTimeout(() => {
      hasBegun = true;
      if (!opensOnRequest.current) void begin();
    }, 0);
    return () => {
      window.clearTimeout(start);
      generation.current += 1;
      if (hasBegun) void client.call('remote.pairCancel', null).catch(() => undefined);
    };
  }, [begin, client]);

  useDaemonEvents((event) => {
    if (event.event === 'remote.pairing') setStage((stage) => after(stage, event.data));
  });

  /** The code or the request ran out here before the daemon said so. */
  const expire = useCallback(() => {
    setStage((stage) =>
      stage.kind === 'waiting'
        ? { kind: 'qrExpired' }
        : stage.kind === 'requested' && !stage.isAllowing
          ? { kind: 'timedOut' }
          : stage,
    );
  }, []);

  /** The system verified the person before the code was made, so the answer comes at once. */
  const allow = useCallback(async () => {
    if (stage.kind !== 'requested' || stage.isAllowing) return;
    const { request } = stage;
    setStage({ kind: 'requested', request, isAllowing: true });
    try {
      const view = await client.call('remote.pairAnswer', { allow: true });
      setStage(
        view.state === 'paired'
          ? { kind: 'paired', name: view.name, isUnverified: view.isUnverified === true }
          : { kind: 'declined' },
      );
    } catch (error) {
      const apiError = toApiError(error);
      const problem = presenceProblem(apiError);
      setStage((current) => {
        // Gone meanwhile: the events already said how it ended.
        if (current.kind !== 'requested') return current;
        if (problem)
          return { kind: 'requested', request: current.request, isAllowing: false, problem };
        return apiError.code === 'not_found'
          ? { kind: 'timedOut' }
          : { kind: 'allowFailed', name: request.name, error: apiError };
      });
    }
  }, [client, stage]);

  const regenerate = useCallback(() => {
    opensOnRequest.current = false;
    void begin();
  }, [begin]);

  return { stage, allow, regenerate, expire };
}
