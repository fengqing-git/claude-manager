import { Check, GitFork } from 'lucide-react';
import { useState } from 'react';
import { Label, Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewTaskStep } from '@/ipc/crewOpsMutations';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Sheet } from '@/ui/Sheet';
import { TextArea } from '@/ui/TextArea';
import { showToast } from '@/ui/Toast';
import { useMemberStanding } from '../chat/useCrewMentions';
import { MemberAvatar } from '../people/MemberAvatar';
import { useRefusal } from '../useRefusal';
import styles from './ForkSheet.module.css';
import { MAX_MESSAGE_BYTES, utf8Length } from './steerImages';

/** Another try at a task: what to do differently, and who does it. The original carries on. */
export function ForkSheet({
  project,
  task,
  onClose,
  onForked,
}: {
  project: CrewProject;
  task: CrewTask;
  onClose: () => void;
  onForked: (task: string) => void;
}) {
  const { t } = useTranslation();
  const refuse = useRefusal();
  const standing = useMemberStanding(project);
  const forking = useCrewTaskStep('crew.forkTask');
  const members = project.members.filter((member) => member.isLead !== true);
  const own = members.find((member) => member.id === task.member)?.id;
  const [member, setMember] = useState(own ?? members[0]?.id ?? '');
  const [direction, setDirection] = useState('');
  const text = direction.trim();
  const isTooLong = utf8Length(text) > MAX_MESSAGE_BYTES;
  const canStart = text !== '' && !isTooLong && !forking.isPending;

  const start = () => {
    if (!canStart) return;
    const other = member !== own && member !== '' ? { member } : {};
    // Not by a per-call callback: the sheet's task may change under it before the answer.
    void forking.mutateAsync({ task: task.id, direction: text, ...other }).then((forked) => {
      showToast({ title: t('crewTask.fork.done'), tone: 'success' });
      onClose();
      onForked((forked as CrewTask).id);
    }, refuse);
  };

  return (
    <Sheet
      isOpen
      onOpenChange={(isOpen) => !isOpen && onClose()}
      title={t('crewTask.fork.title')}
      description={t('crewTask.fork.about', { title: task.title })}
      size="small"
      isDismissable={text === ''}
      footer={(close) => (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            icon={<GitFork aria-hidden="true" />}
            isDisabled={!canStart}
            isPending={forking.isPending}
            onPress={start}
          >
            {t('crewTask.fork.start')}
          </Button>
        </>
      )}
    >
      <div className={styles.form}>
        <TextArea
          label={t('crewTask.fork.direction')}
          placeholder={t('crewTask.fork.placeholder')}
          errorMessage={isTooLong ? t('crewTask.fork.tooLong') : undefined}
          rows={3}
          autoFocus
          value={direction}
          onChange={setDirection}
          onKeyDown={(event) => {
            if (event.key !== 'Enter' || !(event.metaKey || event.ctrlKey)) return;
            event.preventDefault();
            start();
          }}
        />
        {members.length > 0 && (
          <RadioGroup className={styles.members} value={member} onChange={setMember}>
            <Label className={styles.label}>{t('crewTask.fork.member')}</Label>
            <div className={styles.options}>
              {members.map((each) => (
                <Radio key={each.id} value={each.id} className={styles.member}>
                  <MemberAvatar project={project.id} member={each} size={26} />
                  <span className={styles.who}>
                    <span className={styles.name}>{each.name}</span>
                    <span className={styles.standing}>
                      {`${each.workerName} · ${standing(each)}`}
                    </span>
                  </span>
                  <Check className={styles.check} aria-hidden="true" />
                </Radio>
              ))}
            </div>
          </RadioGroup>
        )}
      </div>
    </Sheet>
  );
}
