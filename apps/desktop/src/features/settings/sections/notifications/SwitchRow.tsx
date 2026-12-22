import { useId } from 'react';
import { SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';

export interface SwitchRowProps {
  label: string;
  /** What it covers, under the label and read out with the switch. */
  note?: string;
  isOn: boolean;
  onChange: (isOn: boolean) => void;
}

/** A row that is one switch. */
export function SwitchRow({ label, note, isOn, onChange }: SwitchRowProps) {
  const id = useId();
  const noteId = note && id;
  return (
    <SettingsRow label={label} description={note} descriptionId={noteId}>
      <Switch aria-label={label} aria-describedby={noteId} isSelected={isOn} onChange={onChange} />
    </SettingsRow>
  );
}
