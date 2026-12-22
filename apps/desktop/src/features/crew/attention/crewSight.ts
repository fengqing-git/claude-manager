// What of 協作 the person has on screen now: nothing in sight needs a reminder.
let shownProject: string | null = null;
const listeners = new Set<() => void>();

/** The page shows `project`, or nothing once it went. */
export function setCrewShown(project: string | null): void {
  if (shownProject === project) return;
  shownProject = project;
  for (const listener of listeners) listener();
}

/** The project whose page shows, whether or not the window is in front. */
export function crewShown(): string | null {
  return shownProject;
}

export function subscribeCrewShown(onChange: () => void): () => void {
  listeners.add(onChange);
  return () => {
    listeners.delete(onChange);
  };
}

export function isProjectInSight(project: string): boolean {
  return shownProject === project && document.hasFocus();
}
