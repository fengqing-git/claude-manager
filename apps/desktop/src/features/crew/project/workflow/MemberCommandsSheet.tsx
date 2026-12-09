import { Plus, X } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import type { ApiError, CrewProject } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { TextField } from '@/ui/TextField';
import { useShownProject } from '../../lineup/edits/overlays';
import { useCrewEdits } from '../../lineup/edits/useCrewEdits';
import { MAX_COMMAND_CHARS, MAX_MEMBER_COMMANDS } from '../../lineup/model/limits';
import { secretLines } from '../handbookModel';
import { isTooLong } from './CommandField';
import styles from './Workflow.module.css';

type Problem = 'taken' | 'full' | 'tooLong' | 'secret';

function problemWith(command: string, commands: readonly string[]): Problem | null {
  if (!command) return null;
  if (commands.length >= MAX_MEMBER_COMMANDS) return 'full';
  if (isTooLong(command)) return 'tooLong';
  if (secretLines(command, 1).length > 0) return 'secret';
  return commands.includes(command) ? 'taken' : null;
}

/** What members may run themselves; anything else, they ask 駕駛員 or the person first. */
export function MemberCommandsSheet({
  project: given,
  ...props
}: ModalProps & { project: CrewProject }) {
  const { t } = useTranslation();
  const project = useShownProject(given);
  const edits = useCrewEdits(project.id);
  const commands = project.memberCommands ?? [];
  const rows = useListMotion(commands, (command) => command);
  const [draft, setDraft] = useState('');
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const problem = problemWith(draft.trim(), commands);
  const keep = (memberCommands: string[]) => {
    setRefusal(null);
    return edits.update({ memberCommands }, (error) => setRefusal(toApiError(error)));
  };
  const add = async () => {
    const command = draft.trim();
    if (!command || problem) return;
    setDraft('');
    // Refused, the words come back to be changed.
    if (!(await keep([...commands, command]))) setDraft(command);
  };
  return (
    <Sheet
      {...props}
      size="medium"
      title={t('crewPanels.commands.title')}
      description={t('crewPanels.commands.about')}
      footer={(close) => <Button onPress={close}>{t('crewPanels.common.done')}</Button>}
    >
      <div className={styles.form}>
        <div className={styles.addRow}>
          <TextField
            aria-label={t('crewPanels.commands.add')}
            placeholder={t('crewPanels.commands.placeholder')}
            isMono
            value={draft}
            onChange={(value) => {
              setRefusal(null);
              setDraft(value);
            }}
            errorMessage={
              problem
                ? t(`crewPanels.commands.${problem}`, {
                    count: problem === 'full' ? MAX_MEMBER_COMMANDS : MAX_COMMAND_CHARS,
                  })
                : undefined
            }
            spellCheck="false"
            autoCorrect="off"
            className={styles.addField}
            onKeyDown={(event) => {
              // Other keys go on, so Escape still closes the sheet.
              if (event.key !== 'Enter' || isComposing(event)) {
                event.continuePropagation();
                return;
              }
              event.preventDefault();
              void add();
            }}
          />
          <Button
            icon={<Plus />}
            isDisabled={!draft.trim() || problem !== null}
            onPress={() => void add()}
          >
            {t('crewPanels.commands.addButton')}
          </Button>
        </div>
        {rows.entries.length > 0 ? (
          <ul
            className={styles.list}
            aria-label={t('crewPanels.commands.title')}
            {...rows.listProps}
          >
            {rows.entries.map((entry) => (
              <li key={entry.key} className={styles.item} {...rows.rowProps(entry)}>
                <code className={styles.code}>{entry.item}</code>
                <IconButton
                  label={t('crewPanels.commands.remove', { command: entry.item })}
                  icon={<X />}
                  size="small"
                  onPress={() => void keep(commands.filter((each) => each !== entry.item))}
                />
              </li>
            ))}
          </ul>
        ) : (
          <p className={styles.empty}>{t('crewPanels.commands.empty')}</p>
        )}
        {refusal && <ErrorNotice error={refusal} title={t('crewPanels.common.notSaved')} />}
        <p className={styles.fine}>{t('crewPanels.commands.advisory')}</p>
      </div>
    </Sheet>
  );
}
