import { Eye, EyeOff } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { IconButton } from './IconButton';
import { TextField, type TextFieldProps } from './TextField';

export type SecureFieldProps = Omit<TextFieldProps, 'type' | 'trailing'>;

/** A password field whose text can be revealed while typing. */
export function SecureField(props: SecureFieldProps) {
  const { t } = useTranslation();
  const [isRevealed, setRevealed] = useState(false);
  return (
    <TextField
      autoComplete="off"
      spellCheck="false"
      {...props}
      type={isRevealed ? 'text' : 'password'}
      trailing={
        <IconButton
          size="small"
          label={isRevealed ? t('common.hidePassword') : t('common.showPassword')}
          icon={isRevealed ? <EyeOff /> : <Eye />}
          onPress={() => setRevealed((value) => !value)}
        />
      }
    />
  );
}
