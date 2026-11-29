import {
  TextArea as AriaTextArea,
  TextField as AriaTextField,
  type TextFieldProps as AriaTextFieldProps,
} from 'react-aria-components';
import { classNames } from './classNames';
import { FieldHelp, FieldLabel, type FieldTextProps, fieldStyles } from './FieldParts';
import styles from './TextArea.module.css';

export interface TextAreaProps
  extends Omit<AriaTextFieldProps, 'className' | 'children'>,
    FieldTextProps {
  placeholder?: string;
  /** Visible lines before it scrolls. */
  rows?: number;
  /** Monospaced text, for keys and commands. */
  isMono?: boolean;
  className?: string;
}

/** A labeled field for text that runs over several lines. */
export function TextArea({
  label,
  description,
  errorMessage,
  placeholder,
  rows = 3,
  isMono,
  className,
  ...props
}: TextAreaProps) {
  return (
    <AriaTextField
      {...props}
      isInvalid={props.isInvalid ?? (errorMessage ? true : undefined)}
      className={classNames(fieldStyles.field, className)}
    >
      <FieldLabel>{label}</FieldLabel>
      <AriaTextArea
        rows={rows}
        placeholder={placeholder}
        className={styles.area}
        data-mono={isMono || undefined}
      />
      <FieldHelp description={description} errorMessage={errorMessage} />
    </AriaTextField>
  );
}
