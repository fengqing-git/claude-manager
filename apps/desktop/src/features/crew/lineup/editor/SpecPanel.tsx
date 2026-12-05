import { ChevronLeft, Plus, X } from 'lucide-react';
import { type KeyboardEvent, useId, useState } from 'react';
import { Button, Group, Input, Tag, TagGroup, TagList, TextField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { useCrewHandbook } from '@/ipc/crewQueries';
import type { CrewMember } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { ToggleChip } from '@/ui/Chip';
import type { CrewEdits } from '../edits/useCrewEdits';
import { MAX_HANDBOOK_SECTIONS, MAX_TEMPLATE_CHARS, MAX_TEMPLATE_PARTS } from '../model/limits';
import styles from './SpecPanel.module.css';
import { headingsOf, partProblem, sectionChoices, sectionKey } from './specModel';

const USUAL = ['why', 'do', 'verify', 'keep', 'handIn'] as const;

/** Adds one part at a time; Return adds it, once the input method is done composing. */
function AddPart({ parts, onAdd }: { parts: readonly string[]; onAdd: (part: string) => void }) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState('');
  const problem = partProblem(draft, parts);
  const problemId = useId();
  const add = () => {
    if (!draft.trim() || problem) return;
    onAdd(draft.trim());
    setDraft('');
  };
  return (
    <>
      <div className={styles.add}>
        <TextField
          aria-label={t('crewPanels.spec.add')}
          aria-describedby={problem ? problemId : undefined}
          value={draft}
          onChange={setDraft}
          isInvalid={problem !== null}
          isDisabled={parts.length >= MAX_TEMPLATE_PARTS}
          className={styles.field}
        >
          <Input
            className={styles.input}
            placeholder={
              parts.length >= MAX_TEMPLATE_PARTS
                ? t('crewPanels.spec.full', { count: MAX_TEMPLATE_PARTS })
                : t('crewPanels.spec.placeholder')
            }
            onKeyDown={(event: KeyboardEvent<HTMLInputElement>) => {
              if (event.key !== 'Enter' || isComposing(event)) return;
              event.preventDefault();
              add();
            }}
          />
        </TextField>
        <Button
          className={styles.addButton}
          aria-label={t('crewPanels.spec.add')}
          isDisabled={!draft.trim() || problem !== null}
          onPress={add}
        >
          <Plus aria-hidden="true" />
        </Button>
      </div>
      {problem && (
        <p id={problemId} className={styles.problem} role="alert">
          {t(`crewPanels.spec.${problem}`, {
            count: problem === 'tooLong' ? MAX_TEMPLATE_CHARS : MAX_TEMPLATE_PARTS,
          })}
        </p>
      )}
    </>
  );
}

/** What a task handed to this card should say, and what of the handbook goes with it. */
export function SpecPanel({
  project,
  member,
  edits,
  onBack,
}: {
  project: string;
  member: CrewMember;
  edits: CrewEdits;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const handbook = useCrewHandbook(project);
  const parts = member.specTemplate ?? [];
  const chosen = member.handbookSections ?? [];
  const choices = sectionChoices(headingsOf(handbook.data?.text ?? ''), chosen);
  const gone = choices.filter((choice) => choice.isGone).map((choice) => choice.name);
  const partsId = useId();
  const sectionsId = useId();
  const setParts = (specTemplate: string[]) => edits.patch(member.id, { specTemplate });
  const usual = USUAL.map((part) => t(`crewPanels.spec.usual.${part}`));
  // As parts of their own they start with a capital, where the language has one.
  const asParts = usual.map(
    (word) => word.charAt(0).toLocaleUpperCase(format.locale) + word.slice(1),
  );
  return (
    <div className={styles.panel}>
      <header className={styles.head}>
        <Button
          autoFocus
          className={styles.back}
          aria-label={t('crewLineup.editor.back')}
          onPress={onBack}
        >
          <ChevronLeft aria-hidden="true" />
        </Button>
        <h3 className={styles.title}>{t('crewPanels.spec.title')}</h3>
      </header>

      <section className={styles.section} aria-labelledby={partsId}>
        <h4 id={partsId} className={styles.label}>
          {t('crewPanels.spec.parts')}
        </h4>
        {parts.length === 0 ? (
          <div className={styles.usual}>
            <p>{t('crewPanels.spec.usualAre', { parts: format.list(usual) })}</p>
            <Button className={styles.quietButton} onPress={() => setParts(asParts)}>
              {t('crewPanels.spec.customize')}
            </Button>
          </div>
        ) : (
          <TagGroup
            aria-labelledby={partsId}
            onRemove={(keys) => setParts(parts.filter((part) => !keys.has(part)))}
          >
            <TagList className={styles.parts}>
              {parts.map((part) => (
                <Tag key={part} id={part} textValue={part} className={styles.part}>
                  <span className={styles.partName}>{part}</span>
                  {/* Its name is read with the part's: React Aria joins the two. */}
                  <Button
                    slot="remove"
                    className={styles.remove}
                    aria-label={t('crewPanels.spec.remove')}
                  >
                    <X aria-hidden="true" />
                  </Button>
                </Tag>
              ))}
            </TagList>
          </TagGroup>
        )}
        <AddPart parts={parts} onAdd={(part) => setParts([...parts, part])} />
        <div className={styles.foot}>
          <p className={styles.about}>{t('crewPanels.spec.partsAbout')}</p>
          {parts.length > 0 && (
            <Button className={styles.quietButton} onPress={() => setParts([])}>
              {t('crewPanels.spec.reset')}
            </Button>
          )}
        </div>
      </section>

      <section className={styles.section} aria-labelledby={sectionsId}>
        <h4 id={sectionsId} className={styles.label}>
          {t('crewPanels.spec.sections')}
        </h4>
        {choices.length > 0 ? (
          <Group className={styles.sections} aria-labelledby={sectionsId}>
            {choices.map((choice) => (
              <ToggleChip
                key={choice.name}
                isSelected={choice.isChosen}
                isDisabled={!choice.isChosen && chosen.length >= MAX_HANDBOOK_SECTIONS}
                onChange={(isOn) =>
                  edits.patch(member.id, {
                    handbookSections: isOn
                      ? [...chosen, choice.name]
                      : chosen.filter((name) => sectionKey(name) !== sectionKey(choice.name)),
                  })
                }
                className={choice.isGone ? styles.gone : undefined}
              >
                {choice.name}
              </ToggleChip>
            ))}
          </Group>
        ) : (
          <p className={styles.about}>
            {handbook.isPending ? t('crewPanels.spec.loading') : t('crewPanels.spec.noSections')}
          </p>
        )}
        {gone.length > 0 && (
          <p className={styles.warn}>{t('crewPanels.spec.gone', { names: format.list(gone) })}</p>
        )}
        {choices.length > 0 && <p className={styles.about}>{t('crewPanels.spec.sectionsAbout')}</p>}
      </section>
    </div>
  );
}
