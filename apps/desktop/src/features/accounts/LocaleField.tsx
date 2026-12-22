import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import { Select, SelectItem } from '@/ui/Select';
import { COMMON_LOCALES } from './regionDefaults';

/** `zh_TW.UTF-8` → "中文（台灣）", with the POSIX name kept as a detail. */
export function localeLabel(locale: string, languageTag: string): string {
  const [name = ''] = locale.split('.');
  if (name === 'C') return locale;
  try {
    return (
      new Intl.DisplayNames([languageTag], { type: 'language' }).of(name.replace('_', '-')) ??
      locale
    );
  } catch {
    return locale;
  }
}

export interface LocaleFieldProps {
  value: string | null;
  onChange: (locale: string) => void;
  isDisabled?: boolean;
  /** In place of a language, while there is none. */
  placeholder?: string;
  description?: string;
  errorMessage?: string;
  /** A settings row's label; the field then shows no label of its own. */
  'aria-labelledby'?: string;
  className?: string;
}

/** The language Linux uses for messages, dates, and sorting. */
export function LocaleField({
  value,
  onChange,
  isDisabled,
  placeholder,
  description,
  errorMessage,
  'aria-labelledby': labelledBy,
  className,
}: LocaleFieldProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const isCommon = COMMON_LOCALES.some((locale) => locale === value);
  const choices = value === null || isCommon ? COMMON_LOCALES : [value, ...COMMON_LOCALES];
  return (
    <Select<string>
      label={labelledBy ? undefined : t('accountForm.locale')}
      aria-labelledby={labelledBy}
      value={value}
      onChange={onChange}
      isDisabled={isDisabled}
      placeholder={placeholder}
      description={description}
      errorMessage={errorMessage}
      className={className}
    >
      {choices.map((locale) => (
        <SelectItem
          key={locale}
          id={locale}
          detail={locale}
          textValue={localeLabel(locale, format.locale)}
        >
          {localeLabel(locale, format.locale)}
        </SelectItem>
      ))}
    </Select>
  );
}
