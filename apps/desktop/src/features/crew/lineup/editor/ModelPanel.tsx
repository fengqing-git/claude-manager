import { ChevronLeft } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ModelIdForm } from '@/features/claudeChat/models/ModelIdForm';
import type { CrewMember } from '@/ipc/types';
import type { CrewEdits } from '../edits/useCrewEdits';
import { patchForModel } from '../model/choices';
import { CliModelPanel } from './CliModelPanel';
import styles from './SpecPanel.module.css';
import { useCardChoices } from './useCardChoices';

/** A model the list does not have, by its id; every model of an agent CLI from the catalog. */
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
  const { choices, agent, options, refresh, isRefreshing } = useCardChoices(member);
  const pick = (model: string | undefined) => {
    if (model !== member.model) edits.patch(member.id, patchForModel(choices, member, model));
    onBack();
  };
  if (agent?.cli) {
    return (
      <CliModelPanel
        agent={agent}
        cli={agent.cli}
        model={member.model}
        models={choices.state === 'ready' ? (options?.models ?? []) : []}
        state={choices.state}
        problem={options?.problem}
        isRefreshing={isRefreshing}
        onRefresh={() => void refresh().catch(() => {})}
        onPick={pick}
        onBack={onBack}
      />
    );
  }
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
        <ModelIdForm rows={choices.models} onPick={pick} />
      </section>
    </div>
  );
}
