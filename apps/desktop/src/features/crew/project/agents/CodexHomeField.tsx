import { FolderOpen } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import { IconButton } from '@/ui/IconButton';
import { TextField } from '@/ui/TextField';

/** Where this Codex agent signs in; empty keeps Codex's usual folder. */
export function CodexHomeField({
  value,
  onChange,
  errorMessage,
}: {
  value: string;
  onChange: (value: string) => void;
  errorMessage: string | undefined;
}) {
  const { t } = useTranslation();
  const host = useHost();
  const [isPicking, setPicking] = useState(false);
  const pick = async () => {
    setPicking(true);
    try {
      const folder = await host.pickFolder();
      if (folder) onChange(folder);
    } finally {
      setPicking(false);
    }
  };
  return (
    <TextField
      label={t('crewPanels.agent.codexHome')}
      description={t('crewPanels.agent.codexHomeHint')}
      isMono
      value={value}
      onChange={onChange}
      errorMessage={errorMessage}
      spellCheck="false"
      trailing={
        <IconButton
          label={t('crewPanels.agent.chooseHome')}
          icon={<FolderOpen />}
          size="small"
          isPending={isPicking}
          onPress={() => void pick()}
        />
      }
    />
  );
}
