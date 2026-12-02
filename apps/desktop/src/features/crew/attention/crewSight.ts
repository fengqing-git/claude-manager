// What of 協作 the person has on screen now: nothing in sight needs a reminder.
let shownProject: string | null = null;

/** The page shows `project`, or nothing once it went. */
export function setCrewShown(project: string | null): void {
  shownProject = project;
}

export function isProjectInSight(project: string): boolean {
  return shownProject === project && document.hasFocus();
}
