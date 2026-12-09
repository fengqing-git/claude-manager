import { Goal } from 'lucide-react';
import { useEffect, useRef } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import { Spinner } from '@/ui/Spinner';
import { TalkButton } from '../../ui/TalkButton';
import { CardHead, Mark } from './CardParts';
import type { CardProps } from './cardSetting';
import { GoalRename } from './GoalRename';
import styles from './InboxCard.module.css';
import own from './NewGoalCard.module.css';
import { useAnswers } from './useAnswers';
import { forgetReply, openReply, useReplies } from './useReplies';

/**
 * A goal another goal's 駕駛員 opened: its title, and whose lead opened it. The person goes to it,
 * names it, puts it away or only takes note; each settles the notice.
 */
export function NewGoalCard({ item, setting }: CardProps) {
  const { t } = useTranslation();
  const card = item.key;
  const answers = useAnswers(setting.project.id, card);
  const isRenaming = useReplies((state) => state.open[card] === true);
  const wasRenaming = useRef(isRenaming);
  // Back from the field, the keyboard returns to the button that opened it: it mounts focused.
  const isBack = wasRenaming.current && !isRenaming;
  useEffect(() => {
    wasRenaming.current = isRenaming;
  }, [isRenaming]);
  const goal = item.goal;
  const ask = item.id;
  if (!goal || !ask) return null;

  const title = setting.goalOf(goal)?.title || item.title || '';
  const wrapper = wrapperIn(t('crewRail.tray.newGoalText', { from: '' }));
  const text = item.text
    ? t('crewRail.tray.newGoalText', { from: nestQuotes(item.text, wrapper) })
    : t('crewRail.tray.newGoalTextBare');
  const from = <p className={own.from}>{text}</p>;
  const isOther = (action: string) => answers.running !== null && answers.running !== action;
  const cancel = () => forgetReply(card);
  return (
    <>
      <CardHead
        face={<Mark icon={Goal} />}
        who={t('crewRail.tray.kinds.new_goal')}
        at={item.at}
        onOpen={() => setting.onGoal(goal)}
      />
      {isRenaming ? (
        <GoalRename
          card={card}
          title={title}
          isSaving={answers.running === 'rename'}
          onSave={(name) => (name === title ? cancel() : void answers.renameGoal(goal, name))}
          onCancel={cancel}
        >
          {from}
        </GoalRename>
      ) : (
        <>
          <div className={own.body}>
            <p className={own.title}>{title || t('crew.goals.untitled')}</p>
            {from}
          </div>
          <div className={styles.actions}>
            <TalkButton
              size="small"
              isPending={answers.running === 'open'}
              isDisabled={isOther('open')}
              onPress={() => {
                setting.onGoal(goal);
                void answers.openedGoal(goal, ask);
              }}
            >
              {t('crewRail.tray.openGoal')}
            </TalkButton>
            <TalkButton
              size="small"
              isPending={answers.running === 'dismiss'}
              isDisabled={isOther('dismiss')}
              onPress={() => void answers.dismissAsk(goal, ask)}
            >
              {t('crewRail.tray.gotIt')}
            </TalkButton>
            <Button
              className={styles.quiet}
              autoFocus={isBack}
              isDisabled={answers.running !== null}
              onPress={() => openReply(card)}
            >
              {t('crewRail.tray.rename')}
            </Button>
            <Button
              className={styles.quiet}
              data-end=""
              isPending={answers.running === 'archive'}
              isDisabled={isOther('archive')}
              onPress={() => void answers.archiveGoal(goal, title || t('crew.goals.untitled'))}
            >
              {answers.running === 'archive' && <Spinner size="small" />}
              {t('crewRail.tray.archive')}
            </Button>
          </div>
        </>
      )}
    </>
  );
}
