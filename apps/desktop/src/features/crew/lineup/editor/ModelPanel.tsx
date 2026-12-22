import { ChevronLeft } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ModelIdForm } from '@/features/claudeChat/models/ModelIdForm';
import type { CrewMember } from '@/ipc/types';
import type { CrewEdits } from '../edits/useCrewEdits';
import { patchForModel } from '../model/choices';
import styles from './SpecPanel.module.css';
import { useCardChoices } from './useCardChoices';

/** A model the list does not have, by its id. */
export function ModelPanel({
  member,
  edits,
  onBack,
}: {
  member: CrewMember;
  edits: CrewEdits;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const { choices } = useCardChoices(member);
  return (
    <div className={styles.panel}>
      <header className={styles.head}>
        <Button className={styles.back} aria-label={t('crewLineup.editor.back')} onPress={onBack}>
          <ChevronLeft aria-hidden="true" />
        </Button>
        <h3 className={styles.title}>{t('chat.model.idTitle')}</h3>
      </header>
      <section className={styles.section}>
        <p className={styles.about}>{t('chat.model.idAbout')}</p>
        <ModelIdForm
          rows={choices.models}
          onPick={(id) => {
            edits.patch(member.id, patchForModel(choices, member, id));
            onBack();
          }}
        />
      </section>
    </div>
  );
}
