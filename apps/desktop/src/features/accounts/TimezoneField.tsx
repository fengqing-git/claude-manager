import { useMemo } from 'react';
import { ListBoxItem } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ComboBox } from '@/ui/ComboBox';
import selectStyles from '@/ui/Select.module.css';
import { allTimezones, timezoneLabel } from './regionDefaults';

export interface TimezoneFieldProps {
  value: string | null;
  onChange: (timezone: string) => void;
  isDisabled?: boolean;
  /** In place of a time zone, while there is none. */
  placeholder?: string;
  description?: string;
  errorMessage?: string;
  /** A settings row's label; the field then shows no label of its own. */
  'aria-labelledby'?: string;
  className?: string;
}

/** Any IANA time zone, searchable by city: "Taipei", "New York". */
export function TimezoneField({
  value,
  onChange,
  isDisabled,
  placeholder,
  description,
  errorMessage,
  'aria-labelledby': labelledBy,
  className,
}: TimezoneFieldProps) {
  const { t } = useTranslation();
  const zones = useMemo(
    () => allTimezones(value).map((zone) => ({ id: zone, label: timezoneLabel(zone) })),
    [value],
  );
  return (
    <ComboBox
      label={labelledBy ? undefined : t('accountForm.timezone')}
      aria-labelledby={labelledBy}
      placeholder={placeholder ?? t('accountForm.timezonePlaceholder')}
      defaultItems={zones}
      selectedKey={value}
      onSelectionChange={(key) => {
        if (key !== null) onChange(String(key));
      }}
      isDisabled={isDisabled}
      description={description}
      errorMessage={errorMessage}
      className={className}
    >
      {(zone) => (
        <ListBoxItem id={zone.id} textValue={zone.label} className={selectStyles.item}>
          <span className={selectStyles.itemLabel}>{zone.label}</span>
        </ListBoxItem>
      )}
    </ComboBox>
  );
}
