import type { ReactNode } from 'react';
import type { TeamFileSection } from '../teamsSearch';
import styles from './TeamFile.module.css';

/** The icons the team file's sections carry, drawn in the page's line style. */
const ICONS: Readonly<Record<TeamFileSection | 'team', ReactNode>> = {
  dispatch: (
    <>
      <circle cx="6" cy="6" r="2.5" />
      <circle cx="18" cy="12" r="2.5" />
      <circle cx="6" cy="18" r="2.5" />
      <path d="M8.5 6h3a3 3 0 0 1 3 3v.5M8.5 18h3a3 3 0 0 0 3-3v-.5M14.5 12h1" />
    </>
  ),
  rules: <path d="M4.5 9h13M14 5l4 4-4 4M19.5 15h-13M10 11l-4 4 4 4" />,
  checks: <path d="m5 12.5 4.5 4.5L19 7.5" />,
  memory: (
    <>
      <path d="M5.5 4.5h11a2 2 0 0 1 2 2v13h-11a2 2 0 0 1-2-2z" />
      <path d="M5.5 17.5a2 2 0 0 1 2-2h11M9 8.5h6M9 11.5h4" />
    </>
  ),
  folders: (
    <path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" />
  ),
  team: (
    <>
      <circle cx="9" cy="8" r="3.5" />
      <path d="M2.5 20a6.5 6.5 0 0 1 13 0" />
      <path d="M16 4.6a3.5 3.5 0 0 1 0 6.8M18.5 20a6.5 6.5 0 0 0-3-5.5" />
    </>
  ),
};

/** One part of the team file: its icon and title, what sits beside the title, then its body. */
export function Section({
  id,
  title,
  aside,
  children,
}: {
  id: TeamFileSection | 'team';
  title: string;
  aside?: ReactNode;
  children: ReactNode;
}) {
  const headingId = `team-file-${id}`;
  return (
    <section className={styles.section} data-file-section={id} aria-labelledby={headingId}>
      <div className={styles.sectionHead}>
        <span className={styles.sectionIcon} aria-hidden="true">
          <svg viewBox="0 0 24 24" aria-hidden="true">
            {ICONS[id]}
          </svg>
        </span>
        <h3 id={headingId} className={styles.sectionTitle} tabIndex={-1}>
          {title}
        </h3>
        {aside && <div className={styles.aside}>{aside}</div>}
      </div>
      {children}
    </section>
  );
}
