import { Check, GitMerge, TriangleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { CrewGoal, CrewLanding } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useNow } from '@/lib/useFormat';
import { Spinner } from '@/ui/Spinner';
import { Tooltip } from '@/ui/Tooltip';
import { useGoalChange } from '../crewMutations';
import { isSetAside } from '../model/landing';
import { TalkButton } from '../ui/TalkButton';
import { useRefusal } from '../useRefusal';
import { useWhen } from '../useWhen';
import { requestLeadFocus } from './focusLead';
import styles from './LandingLine.module.css';

function fileName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** Whether the line has anything to say: nothing ahead and nothing landed says nothing. */
function isWorthSaying(landing: CrewLanding | undefined): landing is CrewLanding {
  return (
    landing !== undefined && (landing.state !== 'open' || landing.ahead > 0) && !isSetAside(landing)
  );
}

/** Without what asks for landing: how far ahead the branch is, or that it landed. */
function standingOnly(landing: CrewLanding | undefined): CrewLanding | undefined {
  if (!landing || landing.state === 'landed') return landing;
  const { problem: _problem, files: _files, dismissed: _dismissed, ...rest } = landing;
  return { ...rest, state: 'open' };
}

/**
 * Where the goal's branch stands against the work branch, in one line: how much is not there yet,
 * that it landed, or the one thing only the person can do about it, which they may set aside. A
 * project that hands its work in to its own queue lands nothing here, so there is nothing to do
 * about it.
 */
export function LandingLine({ goal, isHandedIn }: { goal: CrewGoal; isHandedIn: boolean }) {
  const landing = isHandedIn ? standingOnly(goal.landing) : goal.landing;
  return (
    <Collapse isOpen={isWorthSaying(landing)} className={styles.frame}>
      {landing && <Line goal={goal.id} landing={landing} />}
    </Collapse>
  );
}

function Line({ goal, landing }: { goal: string; landing: CrewLanding }) {
  const { t } = useTranslation();
  const when = useWhen();
  const now = useNow(30_000);
  const refuse = useRefusal();
  const land = useGoalChange('crew.landGoal');
  const dismiss = useGoalChange('crew.dismissLanding');
  const { into, files = [] } = landing;
  const isLanding = landing.state === 'landing' || land.isPending;
  let words: string;
  let action: string | null = null;
  switch (landing.state) {
    case 'open':
      // 駕駛員 lands it once all is done: the person's own way is in the goal's menu.
      words = t('crew.landing.open', { count: landing.ahead, into });
      break;
    case 'landing':
      words = t('crew.landing.landing', { into });
      break;
    case 'landed':
      words = landing.at
        ? t('crew.landing.landedAt', { into, time: when.ago(landing.at, now) })
        : t('crew.landing.landed', { into });
      break;
    case 'blocked': {
      const first = files[0] ? fileName(files[0]) : '';
      const some =
        files.length > 1 ? t('crew.landing.files', { file: first, count: files.length }) : first;
      switch (landing.problem) {
        case 'dirty':
          words = some
            ? t('crew.landing.dirty', { files: some })
            : t('crew.landing.dirtyBare', { into });
          action = t('crew.landing.retry');
          break;
        case 'branch_changed':
          words = t('crew.landing.branch_changed', { into });
          action = t('crew.landing.retry');
          break;
        case 'conflict':
          words = some
            ? t('crew.landing.conflict', { into, files: some })
            : t('crew.landing.conflictBare', { into });
          break;
        case 'ask_first':
          words = t('crew.landing.ask_first', { count: landing.ahead, into });
          action = t('crew.landing.land', { into });
          break;
        default:
          words = t('crew.landing.git', { into });
          action = t('crew.landing.retry');
      }
      break;
    }
  }
  const icon = isLanding ? (
    <Spinner size="small" />
  ) : landing.state === 'blocked' && landing.problem !== 'ask_first' ? (
    <TriangleAlert />
  ) : landing.state === 'landed' ? (
    <Check />
  ) : (
    <GitMerge />
  );
  const canDismiss = landing.state === 'blocked' && landing.problem !== 'ask_first';
  return (
    <div
      className={styles.line}
      data-state={isLanding ? 'landing' : landing.state}
      data-problem={landing.problem}
      role={landing.state === 'blocked' ? 'status' : undefined}
    >
      <span className={styles.icon} aria-hidden="true">
        {icon}
      </span>
      <span className={styles.words} title={files.length > 0 ? files.join('\n') : words}>
        {words}
      </span>
      {landing.commit && landing.state === 'landed' && (
        <code className={styles.commit}>{landing.commit.slice(0, 7)}</code>
      )}
      {(action || canDismiss) && !isLanding && (
        <span className={styles.actions}>
          {canDismiss && (
            <Tooltip content={t('crew.landing.dismissTip')}>
              <TalkButton
                size="small"
                aria-label={t('crew.landing.dismissLabel')}
                isPending={dismiss.isPending}
                // The line goes, and its button with it: the focus moves on to the box.
                onPress={() =>
                  void dismiss.mutateAsync({ goal }).then(() => requestLeadFocus(goal), refuse)
                }
              >
                {t('crew.landing.dismiss')}
              </TalkButton>
            </Tooltip>
          )}
          {action && (
            <TalkButton
              variant="primary"
              size="small"
              isDisabled={dismiss.isPending}
              onPress={() => land.mutate({ goal }, { onError: refuse })}
            >
              {action}
            </TalkButton>
          )}
        </span>
      )}
    </div>
  );
}
