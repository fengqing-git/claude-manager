// What the person just changed, shown over a project until the daemon has answered, so a card
// never waits for its own edit and an event in between never shows the old one again.
import { useMemo } from 'react';
import { create } from 'zustand';
import type { CrewProject } from '@/ipc/types';

type Apply = (project: CrewProject) => CrewProject;

interface Overlay {
  id: number;
  project: string;
  /** Safe to apply twice: the daemon's answer may come before the overlay goes. */
  apply: Apply;
}

const useOverlays = create<{ overlays: readonly Overlay[] }>(() => ({ overlays: [] }));
let next = 1;

export function showOverlay(project: string, apply: Apply): number {
  const id = next;
  next += 1;
  useOverlays.setState(({ overlays }) => ({ overlays: [...overlays, { id, project, apply }] }));
  return id;
}

export function changeOverlay(id: number, apply: Apply): void {
  useOverlays.setState(({ overlays }) => ({
    overlays: overlays.map((each) => (each.id === id ? { ...each, apply } : each)),
  }));
}

export function dropOverlay(id: number): void {
  useOverlays.setState(({ overlays }) => ({
    overlays: overlays.filter((each) => each.id !== id),
  }));
}

/** Forgets them all; tests start from the daemon's word. */
export function resetOverlays(): void {
  useOverlays.setState({ overlays: [] });
}

/** The project as the person sees it. */
export function useShownProject(project: CrewProject): CrewProject {
  const overlays = useOverlays((state) => state.overlays);
  return useMemo(
    () =>
      overlays
        .filter((each) => each.project === project.id)
        .reduce((shown, each) => each.apply(shown), project),
    [overlays, project],
  );
}
