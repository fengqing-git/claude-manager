import { useCallback, useEffect, useReducer, useRef, useState } from 'react';
import type { ApiError } from '@/ipc/types';
import { asApiError } from './pickerErrors';
import { hostAncestors } from './pickerPaths';
import {
  fromHostListing,
  fromLinuxListing,
  initialState,
  type Location,
  type PickerState,
  parentLocation,
  pickerReducer,
  startLocation,
} from './pickerState';
import type { PickerAnswer, PickerHost, Places } from './pickerWire';

/** What the shell refused: an answer is kept so the person can resolve it and answer again. */
export interface AcceptProblem {
  error: ApiError;
  answer: PickerAnswer | null;
}

export type Busy = 'accept' | 'browse' | null;

export interface Picker {
  places: Places | null;
  placesError: ApiError | null;
  state: PickerState;
  busy: Busy;
  problem: AcceptProblem | null;
  go(location: Location, select?: string[]): void;
  up(): void;
  retry(): void;
  select(paths: string[]): void;
  setShowHidden(show: boolean): void;
  accept(answer: PickerAnswer): void;
  cancel(): void;
  browse(): void;
  /** Makes a folder where the picker is and selects it; resolves to the error, if any. */
  makeFolder(name: string): Promise<ApiError | null>;
  dismissProblem(): void;
}

/**
 * The picker's state and its calls to the shell, for one request. Every call that comes back
 * `not_found` means the picker is no longer open there: it just closes.
 */
export function usePicker(host: PickerHost, request: number, onDone: () => void): Picker {
  const [state, dispatch] = useReducer(pickerReducer, initialState);
  const [places, setPlaces] = useState<Places | null>(null);
  const [placesError, setPlacesError] = useState<ApiError | null>(null);
  const [busy, setBusy] = useState<Busy>(null);
  const [problem, setProblem] = useState<AcceptProblem | null>(null);
  const visits = useRef(0);
  const isFinished = useRef(false);
  const latest = useRef(state);
  latest.current = state;

  const done = useRef(onDone);
  done.current = onDone;
  const finish = useCallback(() => {
    if (isFinished.current) return;
    isFinished.current = true;
    done.current();
  }, []);

  /** Lists `location`; a folder that cannot be listed falls back to `fallback` when given. */
  const visit = useCallback(
    async (location: Location, select?: string[], fallback?: Location) => {
      const visit = ++visits.current;
      dispatch({ type: 'go', visit, location, select });
      try {
        const listing =
          location.section === 'linux'
            ? fromLinuxListing(await host.linuxList(request, location.path))
            : fromHostListing(await host.list(request, location.path));
        dispatch({ type: 'listed', visit, listing });
      } catch (raw) {
        const error = asApiError(raw);
        if (error.code === 'not_found') finish();
        else if (fallback && visit === visits.current) void visitRef.current(fallback);
        else dispatch({ type: 'failed', visit, error });
      }
    },
    [host, request, finish],
  );
  const visitRef = useRef(visit);
  visitRef.current = visit;

  useEffect(() => {
    let isLive = true;
    host.places(request).then(
      (found) => {
        if (!isLive) return;
        setPlaces(found);
        const start = startLocation(found);
        const home = found.computer.find((place) => place.kind === 'home');
        const fallback =
          found.start && home
            ? { section: 'computer' as const, path: home.path, root: null }
            : undefined;
        void visitRef.current(start, undefined, fallback);
      },
      (raw: unknown) => {
        if (!isLive) return;
        const error = asApiError(raw);
        if (error.code === 'not_found') finish();
        else setPlacesError(error);
      },
    );
    return () => {
      isLive = false;
    };
  }, [host, request, finish]);

  const go = useCallback((location: Location, select?: string[]) => {
    setProblem(null);
    void visitRef.current(location, select);
  }, []);

  const up = useCallback(() => {
    const { location, listing } = latest.current;
    const parent = location && parentLocation(location, listing);
    if (!parent || !location) return;
    // Coming back up, the folder just left stays selected, as in Finder.
    go(parent, [location.path]);
  }, [go]);

  const retry = useCallback(() => {
    const { location } = latest.current;
    if (location) go(location);
  }, [go]);

  const select = useCallback((paths: string[]) => {
    setProblem(null);
    dispatch({ type: 'select', paths });
  }, []);

  const setShowHidden = useCallback((show: boolean) => dispatch({ type: 'showHidden', show }), []);

  const accept = useCallback(
    (answer: PickerAnswer) => {
      if (isFinished.current) return;
      setBusy('accept');
      setProblem(null);
      host.answer(request, answer).then(
        () => finish(),
        (raw: unknown) => {
          const error = asApiError(raw);
          setBusy(null);
          if (error.code === 'not_found') finish();
          else setProblem({ error, answer });
        },
      );
    },
    [host, request, finish],
  );

  const cancel = useCallback(() => {
    if (isFinished.current) return;
    host.answer(request, { kind: 'cancel' }).catch(() => {});
    finish();
  }, [host, request, finish]);

  const browse = useCallback(() => {
    if (isFinished.current) return;
    setBusy('browse');
    host.browse(request).then(
      (path) => {
        setBusy(null);
        if (!path) return;
        // The chosen folder, selected where it is; a disk's root is opened instead.
        const ancestors = hostAncestors(path);
        const parent = ancestors.at(-2);
        if (parent) go({ section: 'computer', path: parent, root: null }, [path]);
        else go({ section: 'computer', path, root: null });
      },
      (raw: unknown) => {
        setBusy(null);
        const error = asApiError(raw);
        if (error.code === 'not_found') finish();
        else setProblem({ error, answer: null });
      },
    );
  }, [host, request, finish, go]);

  const makeFolder = useCallback(
    async (name: string): Promise<ApiError | null> => {
      const { location, listing } = latest.current;
      if (!location || !listing || location.section === 'linux') return null;
      try {
        const path = await host.makeFolder(request, listing.path, name);
        go({ ...location, path: listing.path }, [path]);
        return null;
      } catch (raw) {
        const error = asApiError(raw);
        if (error.code === 'not_found') finish();
        return error;
      }
    },
    [host, request, finish, go],
  );

  const dismissProblem = useCallback(() => setProblem(null), []);

  return {
    places,
    placesError,
    state,
    busy,
    problem,
    go,
    up,
    retry,
    select,
    setShowHidden,
    accept,
    cancel,
    browse,
    makeFolder,
    dismissProblem,
  };
}
