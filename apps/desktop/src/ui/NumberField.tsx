import { Minus, Plus } from 'lucide-react';
import {
  NumberField as AriaNumberField,
  type NumberFieldProps as AriaNumberFieldProps,
  Button,
  Group,
  Input,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from './classNames';
import { FieldHelp, FieldLabel, type FieldTextProps, fieldStyles } from './FieldParts';
import styles from './NumberField.module.css';

export interface NumberFieldProps
  extends Omit<AriaNumberFieldProps, 'className' | 'children'>,
    FieldTextProps {
  className?: string;
}

/** A number with stepper buttons; units come from `formatOptions`. */
export function NumberField({
  label,
  description,
  errorMessage,
  className,
  ...props
}: NumberFieldProps) {
  const { t } = useTranslation();
  return (
    <AriaNumberField
      {...props}
      isInvalid={props.isInvalid ?? (errorMessage ? true : undefined)}
      className={classNames(fieldStyles.field, className)}
    >
      <FieldLabel>{label}</FieldLabel>
      <Group className={classNames(fieldStyles.box, styles.group)}>
        <Input className={classNames(fieldStyles.input, styles.input)} />
        <div className={styles.steppers}>
          <Button slot="decrement" className={styles.step} aria-label={t('common.decrease')}>
            <Minus aria-hidden="true" />
          </Button>
          <Button slot="increment" className={styles.step} aria-label={t('common.increase')}>
            <Plus aria-hidden="true" />
          </Button>
        </div>
      </Group>
      <FieldHelp description={description} errorMessage={errorMessage} />
    </AriaNumberField>
  );
}
