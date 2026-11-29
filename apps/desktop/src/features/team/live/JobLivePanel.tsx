import { useNavigate } from '@tanstack/react-router';
import { ArrowUpRight } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { ICON_XS } from '@/features/claudeChat/kit/icons';
import { Caret } from '@/features/claudeChat/tasks/TaskCard';
import { TaskComposer } from '@/features/team/steer/TaskComposer';
import { taskSearch } from '@/features/teams/taskLink';
import type { TeamJob } from '@/ipc/types';
import { isWorking } from '../jobState';
import styles from './JobLivePanel.module.css';
import { LiveTranscript } from './LiveTranscript';
import { useLiveOpen } from './liveOpenState';
import { useJobTranscript } from './useJobTranscript';

/**
 * Under a task's card: what the helper does and says, folded away until asked for and then
 * followed in a small box, with the way to the whole of it on the board. Read only while open.
 */
export function JobLivePanel({ job }: { job: TeamJob }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const panel = useId();
  const [isOpen, setIsOpen] = useLiveOpen(job.id);
  const transcript = useJobTranscript(job.id, { enabled: isOpen });
  const isRunning = isWorking(job.state);
  return (
    <div className={styles.live} data-open={isOpen || undefined}>
      <div className={styles.bar}>
        <button
          type="button"
          className={styles.toggle}
          aria-expanded={isOpen}
          aria-controls={panel}
          onClick={() => setIsOpen(!isOpen)}
        >
          <Caret isOpen={isOpen} />
          {t('teamLive.toggle')}
          {isRunning && <span className={styles.dot} aria-hidden="true" />}
        </button>
        {isOpen && (
          <button
            type="button"
            className={styles.away}
            onClick={() => void navigate({ to: '/team', search: taskSearch(job) })}
          >
            {t('teamLive.openBoard')}
            <ArrowUpRight {...ICON_XS} />
          </button>
        )}
      </div>
      <div id={panel} className={styles.panel} hidden={!isOpen}>
        {isOpen && (
          <>
            <div className={styles.frame}>
              <LiveTranscript job={job} transcript={transcript} isCompact />
            </div>
            <TaskComposer job={job} input={transcript.input} compact />
          </>
        )}
      </div>
    </div>
  );
}
