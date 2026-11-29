import { CircleAlert } from 'lucide-react';
import type { ReactNode } from 'react';
import { FieldError, Label, Text } from 'react-aria-components';
import styles from './Field.module.css';

export interface FieldTextProps {
  label?: ReactNode;
  description?: ReactNode;
  errorMessage?: ReactNode;
}

export function FieldLabel({ children }: { children?: ReactNode }) {
  return children ? <Label className={styles.label}>{children}</Label> : null;
}

export function FieldHelp({ description, errorMessage }: FieldTextProps) {
  return (
    <>
      {description && (
        <Text slot="description" className={styles.description}>
          {description}
        </Text>
      )}
      <FieldError className={styles.error}>
        <CircleAlert aria-hidden="true" />
        <span>{errorMessage}</span>
      </FieldError>
    </>
  );
}

export { styles as fieldStyles };
