import { Check, Search, X } from 'lucide-react';
import { useState } from 'react';
import { Button, Input, SearchField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewDecisions } from '@/ipc/crewOpsQueries';
import type { CrewDecision } from '@/ipc/types';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { pluginWho } from '../model/plugins';
import { useSettled } from '../rail/useTaskSearch';
import { LoadProblem } from '../ui/LoadProblem';
import { useCrewNav } from '../useCrewNav';
import { useWhen } from '../useWhen';
import styles from './Decisions.module.css';

type Scope = 'goal' | 'project';
type Outcome = 'answered' | 'replied' | 'dismissed' | 'seen';

/** A question is answered or needed no answer; a report's line is replied to or seen. */
function outcomeOf({ kind, answer }: CrewDecision): Outcome {
  if (kind === 'report') return answer === undefined ? 'seen' : 'replied';
  return answer === undefined ? 'dismissed' : 'answered';
}

function DecisionRow({
  decision,
  showsGoal,
  onOpen,
}: {
  decision: CrewDecision;
  showsGoal: boolean;
  onOpen: (goal: string) => void;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const options = decision.options ?? [];
  const { answer } = decision;
  const chosen = answer !== undefined && options.includes(answer) ? answer : undefined;
  const who =
    decision.by === 'plugin'
      ? pluginWho(t, decision.plugin)
      : t(`crewPanels.decisions.by.${decision.by === 'lead' ? 'lead' : 'you'}`);
  const urgency = decision.urgency === 'normal' ? undefined : decision.urgency;
  return (
    <li className={styles.row}>
      <div className={styles.rowHead}>
        <span className={styles.kind}>
          {t(`crewRail.tray.kinds.${decision.kind === 'report' ? 'report' : 'ask'}`)}
        </span>
        {urgency && (
          <span className={styles.urgency} data-urgency={urgency}>
            {t(`crewRail.tray.urgency.${urgency}`)}
          </span>
        )}
        <time className={styles.time} dateTime={decision.at}>
          {when.clock(decision.at)}
        </time>
      </div>
      <p className={styles.question}>{decision.text}</p>
      {options.length > 0 && (
        <ul className={styles.options} aria-label={t('crewPanels.decisions.options')}>
          {options.map((option) => (
            <li key={option} className={styles.option} data-chosen={option === chosen || undefined}>
              {option === chosen && <Check className={styles.check} aria-hidden="true" />}
              <span>{option}</span>
              {option === chosen && (
                <span className={styles.hidden}>{t('crewPanels.decisions.chosen')}</span>
              )}
              {option === decision.recommended && (
                <span className={styles.recommended}>{t('crewRail.tray.recommended')}</span>
              )}
            </li>
          ))}
        </ul>
      )}
      {answer !== undefined && chosen === undefined && <p className={styles.answer}>{answer}</p>}
      <p className={styles.meta}>
        <span>{t(`crewPanels.decisions.outcome.${outcomeOf(decision)}`, { who })}</span>
        {showsGoal && (
          <>
            <span aria-hidden="true">·</span>
            <Button className={styles.goal} onPress={() => onOpen(decision.goal)}>
              {decision.title || t('crew.goals.untitled')}
            </Button>
          </>
        )}
      </p>
    </li>
  );
}

/**
 * 決定紀錄: what the person answered or dismissed of the leads' questions and the reports' lines,
 * newest first and found by their words, of one goal or of the whole project.
 */
export function DecisionsSheet({
  project,
  goal,
  ...props
}: ModalProps & { project: string; goal?: string | undefined }) {
  const { t } = useTranslation();
  const go = useCrewNav();
  const [scope, setScope] = useState<Scope>(goal ? 'goal' : 'project');
  const [typed, setTyped] = useState('');
  const text = useSettled(typed.trim());
  const ofGoal = scope === 'goal' && goal ? goal : null;
  const query = useCrewDecisions({ project, goal: ofGoal, text });
  const decisions = query.data?.pages.flatMap((page) => page.decisions) ?? [];
  const open = (to: string) => {
    props.onOpenChange(false);
    go({ tab: 'chat', goal: to });
  };
  return (
    <Sheet {...props} size="medium" title={t('crewPanels.decisions.title')}>
      <div className={styles.page}>
        <div className={styles.bar}>
          <SearchField
            className={styles.search}
            aria-label={t('crewPanels.decisions.search')}
            value={typed}
            onChange={setTyped}
          >
            <Search className={styles.searchIcon} aria-hidden="true" />
            <Input className={styles.searchInput} placeholder={t('crewPanels.decisions.search')} />
            {typed && (
              <Button className={styles.searchClear} aria-label={t('crewPanels.decisions.clear')}>
                <X aria-hidden="true" />
              </Button>
            )}
          </SearchField>
          {goal && (
            <SegmentedControl
              aria-label={t('crewPanels.decisions.scope')}
              segments={[
                { id: 'goal', label: t('crewPanels.decisions.goal') },
                { id: 'project', label: t('crewPanels.decisions.project') },
              ]}
              value={scope}
              onChange={setScope}
            />
          )}
        </div>
        {query.error && !query.data ? (
          <LoadProblem
            error={query.error}
            title={t('crewPanels.decisions.unread')}
            onRetry={() => void query.refetch()}
            isCompact
          />
        ) : !query.data ? (
          <div className={styles.loading}>
            <Spinner label={t('common.loading')} />
          </div>
        ) : decisions.length === 0 ? (
          <p className={styles.quiet}>
            {text ? t('crewPanels.decisions.notFound', { text }) : t('crewPanels.decisions.none')}
          </p>
        ) : (
          <ul
            className={styles.list}
            aria-label={t('crewPanels.decisions.title')}
            aria-busy={query.isPlaceholderData || undefined}
          >
            {decisions.map((decision) => (
              <DecisionRow
                key={decision.id}
                decision={decision}
                showsGoal={ofGoal === null}
                onOpen={open}
              />
            ))}
          </ul>
        )}
        {query.hasNextPage && (
          <Button
            className={styles.more}
            isPending={query.isFetchingNextPage}
            onPress={() => void query.fetchNextPage()}
          >
            {t('crewPanels.decisions.more')}
          </Button>
        )}
      </div>
    </Sheet>
  );
}
