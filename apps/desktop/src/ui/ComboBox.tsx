import { ChevronDown } from 'lucide-react';
import type { ReactNode } from 'react';
import {
  ComboBox as AriaComboBox,
  type ComboBoxProps as AriaComboBoxProps,
  Button,
  Group,
  Input,
  type Key,
  ListBox,
} from 'react-aria-components';
import styles from './ComboBox.module.css';
import { classNames } from './classNames';
import { FieldHelp, FieldLabel, type FieldTextProps, fieldStyles } from './FieldParts';
import { PopoverSurface } from './Popover';
import selectStyles from './Select.module.css';

export interface ComboBoxProps<T extends object>
  extends Omit<AriaComboBoxProps<T>, 'className' | 'children'>,
    FieldTextProps {
  placeholder?: string;
  className?: string;
  children: ReactNode | ((item: T) => ReactNode);
}

/** A text field with a filtered list of suggestions, such as time zones. */
export function ComboBox<T extends object>({
  label,
  description,
  errorMessage,
  placeholder,
  className,
  children,
  ...props
}: ComboBoxProps<T>) {
  return (
    <AriaComboBox
      menuTrigger="focus"
      {...props}
      isInvalid={props.isInvalid ?? (errorMessage ? true : undefined)}
      className={classNames(fieldStyles.field, className)}
    >
      <FieldLabel>{label}</FieldLabel>
      <Group className={classNames(fieldStyles.box, styles.group)}>
        <Input className={fieldStyles.input} placeholder={placeholder} />
        <Button className={styles.button}>
          <ChevronDown aria-hidden="true" />
        </Button>
      </Group>
      <FieldHelp description={description} errorMessage={errorMessage} />
      <PopoverSurface placement="bottom start" className={selectStyles.popover}>
        <ListBox<T> className={selectStyles.list}>{children}</ListBox>
      </PopoverSurface>
    </AriaComboBox>
  );
}

export type { Key };
