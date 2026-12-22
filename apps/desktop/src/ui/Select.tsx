import { Check, ChevronsUpDown } from 'lucide-react';
import type { ReactNode } from 'react';
import {
  Select as AriaSelect,
  type SelectProps as AriaSelectProps,
  Button,
  Header,
  type Key,
  ListBox,
  ListBoxItem,
  type ListBoxItemProps,
  ListBoxSection,
  SelectValue,
} from 'react-aria-components';
import { classNames } from './classNames';
import { FieldHelp, FieldLabel, type FieldTextProps, fieldStyles } from './FieldParts';
import { PopoverSurface } from './Popover';
import styles from './Select.module.css';

export interface SelectProps<K extends Key>
  extends Omit<AriaSelectProps<object>, 'className' | 'children' | 'value' | 'onChange'>,
    FieldTextProps {
  value: K | null;
  onChange: (value: K) => void;
  /** `fill` stretches the trigger to the field's width. */
  width?: 'auto' | 'fill';
  className?: string;
  children: ReactNode;
}

/** A pop-up button that picks one option. */
export function Select<K extends Key>({
  label,
  description,
  errorMessage,
  value,
  onChange,
  width = 'fill',
  className,
  children,
  ...props
}: SelectProps<K>) {
  return (
    <AriaSelect
      {...props}
      value={value}
      onChange={(key) => {
        if (key !== null) onChange(key as K);
      }}
      isInvalid={props.isInvalid ?? (errorMessage ? true : undefined)}
      className={classNames(fieldStyles.field, className)}
      data-width={width}
    >
      <FieldLabel>{label}</FieldLabel>
      <Button className={styles.trigger}>
        {/* The trigger shows only the chosen item's text, not its check mark or detail. */}
        <SelectValue className={styles.value}>
          {({ selectedText, isPlaceholder, defaultChildren }) =>
            isPlaceholder ? defaultChildren : selectedText
          }
        </SelectValue>
        <ChevronsUpDown aria-hidden="true" className={styles.chevron} />
      </Button>
      <FieldHelp description={description} errorMessage={errorMessage} />
      <PopoverSurface placement="bottom start" className={styles.popover}>
        <ListBox className={styles.list}>{children}</ListBox>
      </PopoverSurface>
    </AriaSelect>
  );
}

/** Options that belong together, set off from those before them; `title` says what they are. */
export function SelectSection({ title, children }: { title?: string; children: ReactNode }) {
  return (
    <ListBoxSection className={styles.section}>
      {title && <Header className={styles.header}>{title}</Header>}
      {children}
    </ListBoxSection>
  );
}

export interface SelectItemProps extends Omit<ListBoxItemProps, 'className' | 'children'> {
  children: ReactNode;
  /** Secondary text after the label, such as a proxy's address. */
  detail?: ReactNode;
  /** A line or two under the label, such as what a model is for. */
  description?: ReactNode;
  icon?: ReactNode;
}

export function SelectItem({
  children,
  detail,
  description,
  icon,
  textValue,
  ...props
}: SelectItemProps) {
  return (
    <ListBoxItem
      {...props}
      textValue={textValue ?? (typeof children === 'string' ? children : undefined)}
      className={styles.item}
      data-described={description ? true : undefined}
    >
      {({ isSelected }) => (
        <>
          <span className={styles.check}>{isSelected && <Check aria-hidden="true" />}</span>
          {icon && <span className={styles.icon}>{icon}</span>}
          {description ? (
            <span className={styles.text}>
              <span className={styles.itemLabel}>{children}</span>
              <span className={styles.description}>{description}</span>
            </span>
          ) : (
            <span className={styles.itemLabel}>{children}</span>
          )}
          {detail && <span className={styles.detail}>{detail}</span>}
        </>
      )}
    </ListBoxItem>
  );
}
