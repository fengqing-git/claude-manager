import { ShieldAlert, TriangleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { baseName } from '@/lib/paths';
import { TextField } from '@/ui/TextField';
import { charLength, MAX_COMMAND_CHARS } from '../../lineup/model/limits';
import { type CommandRisk, commandRisks } from './commandRisk';
import styles from './Workflow.module.css';

const SHOWN_RISKS = 3;

/** Says that what is typed here runs as the person, on this computer. */
export function RunsAsYou({ children }: { children: string }) {
  return (
    <p className={styles.runsAsYou}>
      <ShieldAlert aria-hidden="true" />
      <span>{children}</span>
    </p>
  );
}

export function isTooLong(command: string): boolean {
  return charLength(command.trim()) > MAX_COMMAND_CHARS;
}

function RiskNotes({ risks }: { risks: readonly CommandRisk[] }) {
  const { t } = useTranslation();
  const more = risks.length - SHOWN_RISKS;
  return (
    <div aria-live="polite">
      {risks.length > 0 && (
        <ul className={styles.risks} aria-label={t('crewPanels.command.risks')}>
          {risks.slice(0, SHOWN_RISKS).map((risk) => (
            <li key={`${risk.kind}:${risk.word}`}>
              <TriangleAlert aria-hidden="true" />
              <span>
                {risk.kind === 'file'
                  ? t('crewPanels.command.risk.file', {
                      word: risk.word,
                      folder: baseName(risk.folder),
                    })
                  : t(`crewPanels.command.risk.${risk.kind}`, { word: risk.word })}
              </span>
            </li>
          ))}
          {more > 0 && (
            <li className={styles.moreRisks}>
              {t('crewPanels.command.risk.more', { count: more })}
            </li>
          )}
        </ul>
      )}
    </div>
  );
}

/** A command on one line, with what of it crew members could change. */
export function CommandField({
  label,
  description,
  placeholder,
  value,
  onChange,
  folders,
}: {
  label: string;
  description?: string;
  placeholder?: string;
  value: string;
  onChange: (value: string) => void;
  /** Those members can change, the project's own first. */
  folders: readonly string[];
}) {
  const { t } = useTranslation();
  return (
    <div className={styles.command}>
      <TextField
        label={label}
        description={description}
        placeholder={placeholder}
        isMono
        value={value}
        onChange={onChange}
        spellCheck="false"
        autoCorrect="off"
        errorMessage={
          isTooLong(value)
            ? t('crewPanels.command.tooLong', { count: MAX_COMMAND_CHARS })
            : undefined
        }
      />
      <RiskNotes risks={commandRisks(value, folders)} />
    </div>
  );
}
