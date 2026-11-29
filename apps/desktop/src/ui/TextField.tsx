import type { ReactNode, Ref } from 'react';
import {
  TextField as AriaTextField,
  type TextFieldProps as AriaTextFieldProps,
  Group,
  Input,
} from 'react-aria-components';
import { classNames } from './classNames';
import { FieldHelp, FieldLabel, type FieldTextProps, fieldStyles as styles } from './FieldParts';

export interface TextFieldProps
  extends Omit<AriaTextFieldProps, 'className' | 'children'>,
    FieldTextProps {
  placeholder?: string;
  size?: 'regular' | 'large';
  /** Monospaced input, for addresses, commands, and paths. */
  isMono?: boolean;
  leading?: ReactNode;
  trailing?: ReactNode;
  className?: string;
  inputRef?: Ref<HTMLInputElement>;
}

export function TextField({
  label,
  description,
  errorMessage,
  placeholder,
  size = 'regular',
  isMono,
  leading,
  trailing,
  className,
  inputRef,
  ...props
}: TextFieldProps) {
  return (
    <AriaTextField
      {...props}
      isInvalid={props.isInvalid ?? (errorMessage ? true : undefined)}
      className={classNames(styles.field, className)}
    >
      <FieldLabel>{label}</FieldLabel>
      <Group className={styles.box} data-size={size} data-mono={isMono || undefined}>
        {leading && <span className={styles.adornment}>{leading}</span>}
        <Input ref={inputRef} className={styles.input} placeholder={placeholder} />
        {trailing && <span className={styles.adornment}>{trailing}</span>}
      </Group>
      <FieldHelp description={description} errorMessage={errorMessage} />
    </AriaTextField>
  );
}
