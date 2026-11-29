import { CircleCheck, ClipboardPaste } from 'lucide-react';
import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { TextField } from '@/ui/TextField';
import styles from './SshServerEditor.module.css';

/**
 * 「貼上 SSH 指令」: text that arrives in one piece (a paste) fills the fields below at once;
 * typed text is read when the person presses Return or leaves the field, so a half-typed
 * command never fills anything.
 */
export function PasteCommandField({
  onApply,
  autoFocus,
}: {
  onApply: (text: string) => boolean;
  autoFocus?: boolean;
}) {
  const { t } = useTranslation();
  const [text, setText] = useState('');
  const [state, setState] = useState<'idle' | 'filled' | 'invalid'>('idle');
  const previous = useRef('');

  const apply = (value: string): boolean => {
    if (!value.trim() || !onApply(value)) return false;
    setState('filled');
    setText('');
    previous.current = '';
    return true;
  };

  return (
    <TextField
      label={t('sshServers.editor.paste')}
      placeholder={t('sshServers.editor.pastePlaceholder')}
      value={text}
      isMono
      autoFocus={autoFocus}
      leading={<ClipboardPaste />}
      autoComplete="off"
      spellCheck="false"
      onChange={(value) => {
        const grewBy = value.length - previous.current.length;
        previous.current = value;
        setText(value);
        if (grewBy > 1 && apply(value)) return;
        if (state !== 'idle') setState('idle');
      }}
      onKeyDown={(event) => {
        if (event.key !== 'Enter') return;
        // Return reads the command instead of submitting the form underneath.
        event.preventDefault();
        if (!apply(text) && text.trim()) setState('invalid');
      }}
      onBlur={() => {
        if (text.trim() && !apply(text)) setState('invalid');
      }}
      errorMessage={state === 'invalid' ? t('sshServers.editor.pasteInvalid') : undefined}
      description={
        state === 'filled' ? (
          <span className={styles.filled}>
            <CircleCheck aria-hidden="true" />
            {t('sshServers.editor.pasteFilled')}
          </span>
        ) : undefined
      }
    />
  );
}
