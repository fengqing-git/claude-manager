import { FileText } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Team } from '@/ipc/types';
import type { TeamsTab } from '../teamsSearch';
import styles from './TeamHeader.module.css';
import { TeamSwitcher } from './TeamSwitcher';
import { TeamTabs } from './TeamTabs';
import { useSummaryLine } from './useSummaryLine';

/**
 * The top bar (v3「泳道」), on the window buttons' line: the team picker at the start, the
 * three modes in the middle, and at the end how many tasks are under way and the team file.
 */
export function TeamHeader({
  team,
  teams,
  tab,
  panel,
  isFileOpen,
  onTab,
  onSwitch,
  onNewTeam,
  onFile,
}: {
  team: Team;
  teams: readonly Team[];
  tab: TeamsTab;
  panel: string;
  isFileOpen: boolean;
  onTab: (tab: TeamsTab) => void;
  onSwitch: (team: string) => void;
  onNewTeam: () => void;
  onFile: () => void;
}) {
  const { t } = useTranslation();
  const { summary } = useSummaryLine(team);
  const running = summary.running;
  return (
    <header className={styles.header} data-tauri-drag-region>
      <div className={styles.start} data-tauri-drag-region>
        <h1 className={styles.title} tabIndex={-1} data-page-title>
          <TeamSwitcher team={team} teams={teams} onSwitch={onSwitch} onNew={onNewTeam} />
        </h1>
      </div>
      <TeamTabs tab={tab} panel={panel} onChange={onTab} />
      <div className={styles.end} data-tauri-drag-region>
        <span className={styles.pulse} data-live={running > 0 || undefined}>
          <i className={styles.pulseDot} aria-hidden="true" />
          <span className={styles.pulseText}>
            {running > 0 ? t('teams.header.running', { count: running }) : t('teams.header.idle')}
          </span>
        </span>
        <button
          type="button"
          className={styles.file}
          aria-haspopup="dialog"
          aria-expanded={isFileOpen}
          onClick={onFile}
        >
          <FileText size={14} strokeWidth={1.8} aria-hidden="true" />
          <span className={styles.fileLabel}>{t('teams.header.file')}</span>
        </button>
      </div>
    </header>
  );
}
