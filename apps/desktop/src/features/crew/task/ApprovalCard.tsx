import { ShieldQuestion, TriangleAlert } from 'lucide-react';
import { useId, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { useCrewTaskStep } from '@/ipc/crewOpsMutations';
import { useHost } from '@/ipc/DaemonProvider';
import type { CrewQuestion, CrewTask } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { useFormat, useNow } from '@/lib/useFormat';
import { CopyButton } from '@/ui/CopyButton';
import { showToast } from '@/ui/Toast';
import { TalkButton } from '../ui/TalkButton';
import { useRefusal } from '../useRefusal';
import styles from './ApprovalCard.module.css';
import { commandParts } from './commandText';
import { FootCard } from './FootCard';

/**
 * A member asks to run a command: the whole of it, what is not seen in it named, then run it or
 * not. One asked of 監工 only says so, until the person decides it instead.
 */
export function ApprovalCard({ task, question }: { task: CrewTask; question: CrewQuestion }) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(60_000);
  const host = useHost();
  const refuse = useRefusal();
  const noteId = useId();
  const labelId = useId();
  const [note, setNote] = useState('');
  const [decision, setDecision] = useState<boolean | null>(null);
  const [isMine, setIsMine] = useState(question.to === 'you');
  const deciding = useCrewTaskStep('crew.approve');
  const command = question.command ?? '';
  const parts = useMemo(() => commandParts(command), [command]);
  const hasHidden = parts.some((part) => part.isHidden);
  const name = spacedName(task.memberName);

  const decide = (approve: boolean) => {
    if (deciding.isPending) return;
    setDecision(approve);
    const said = note.trim();
    // Not by a per-call callback: the card goes once the task moves on, perhaps first.
    void deciding
      .mutateAsync({
        task: task.id,
        question: question.id,
        approve,
        ...(said ? { note: said } : {}),
      })
      .then(
        () =>
          showToast({
            title: tightenPunctuation(
              t(approve ? 'crewTask.approval.approved' : 'crewTask.approval.denied', { name }),
            ),
            tone: approve ? 'success' : 'neutral',
          }),
        refuse,
      );
  };

  return (
    <FootCard
      tone={isMine ? 'you' : 'quiet'}
      icon={<ShieldQuestion />}
      title={t(question.to === 'you' ? 'crewTask.approval.title' : 'crewTask.approval.lead')}
      aside={format.relative(question.at, now)}
    >
      {question.text && <p className={styles.text}>{question.text}</p>}
      <div className={styles.command}>
        <span id={labelId} className="visually-hidden">
          {t('crewTask.approval.command')}
        </span>
        {/* biome-ignore lint/a11y/useSemanticElements: a long command is a scrolled region. */}
        {/* biome-ignore lint/a11y/noNoninteractiveTabindex: the keyboard scrolls it. */}
        <div className={styles.scroll} role="region" aria-labelledby={labelId} tabIndex={0}>
          <pre className={styles.code}>
            {parts.map((part, index) =>
              part.isHidden ? (
                // biome-ignore lint/suspicious/noArrayIndexKey: pieces of one fixed command.
                <mark key={index} className={styles.hidden}>
                  {part.text}
                </mark>
              ) : (
                part.text
              ),
            )}
          </pre>
        </div>
        <CopyButton
          className={styles.copy}
          size="small"
          label={t('crewTask.approval.copy')}
          confirmsInTooltip
          onCopy={() => host.copyText(command)}
        />
      </div>
      {hasHidden && (
        <p className={styles.warn}>
          <TriangleAlert aria-hidden="true" />
          {t('crewTask.approval.hidden')}
        </p>
      )}
      <p className={styles.where}>
        {tightenPunctuation(
          t('account' in task.worker ? 'crewTask.approval.runsBy' : 'crewTask.approval.runsHere', {
            name,
          }),
        )}
      </p>
      {isMine ? (
        <div className={styles.decide}>
          <input
            id={noteId}
            className={styles.note}
            type="text"
            value={note}
            placeholder={t('crewTask.approval.note')}
            aria-label={t('crewTask.approval.note')}
            onChange={(event) => setNote(event.target.value)}
            onKeyDown={(event) => {
              // Return must not approve by chance: the buttons decide.
              if (event.key === 'Enter' && !isComposing(event)) event.preventDefault();
            }}
          />
          <TalkButton
            isDisabled={deciding.isPending && decision !== false}
            isPending={deciding.isPending && decision === false}
            onPress={() => decide(false)}
          >
            {t('crewTask.approval.deny')}
          </TalkButton>
          <TalkButton
            variant="primary"
            isDisabled={deciding.isPending && decision !== true}
            isPending={deciding.isPending && decision === true}
            onPress={() => decide(true)}
          >
            {t('crewTask.approval.approve')}
          </TalkButton>
        </div>
      ) : (
        <TalkButton
          variant="link"
          size="small"
          className={styles.take}
          onPress={() => setIsMine(true)}
        >
          {t('crewTask.approval.decide')}
        </TalkButton>
      )}
    </FootCard>
  );
}
