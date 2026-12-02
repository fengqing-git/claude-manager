import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useInstances } from '@/ipc/queries';
import type { CrewProject } from '@/ipc/types';
import { TextField } from '@/ui/TextField';
import { projectName } from '../header/projectName';
import { useTyping } from '../lineup/editor/useTyping';
import type { CrewEdits } from '../lineup/edits/useCrewEdits';
import { charLength, MAX_NAME_CHARS } from '../lineup/model/limits';

const REST_MS = 500;

/** The project's name, kept as it is typed; emptied, the project goes by its folder again. */
export function NameSection({ project, edits }: { project: CrewProject; edits: CrewEdits }) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  const [draft, setDraft] = useState<string | null>(null);
  const timer = useRef<number | null>(null);
  const unsent = useRef<string | null>(null);
  const value = draft ?? project.name ?? '';
  const isLong = charLength(value.trim()) > MAX_NAME_CHARS;

  const send = useRef(() => {});
  send.current = () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
    const name = unsent.current;
    unsent.current = null;
    if (name !== null && name !== (project.name ?? '')) void edits.update({ name });
  };
  useEffect(() => () => send.current(), []);

  const { typed, composition } = useTyping((text) => {
    const name = text.trim();
    if (charLength(name) > MAX_NAME_CHARS) {
      unsent.current = null;
      return;
    }
    unsent.current = name;
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => send.current(), REST_MS);
  });
  return (
    <div {...composition} role="presentation">
      <TextField
        label={t('crewLineup.project.name')}
        placeholder={projectName({ ...project, name: undefined }, instances, t)}
        value={value}
        size="large"
        errorMessage={isLong ? t('crewLineup.name.long', { max: MAX_NAME_CHARS }) : undefined}
        onChange={(text) => {
          setDraft(text);
          typed(text);
        }}
        onBlur={() => {
          send.current();
          if (!isLong) setDraft(null);
        }}
      />
    </div>
  );
}
