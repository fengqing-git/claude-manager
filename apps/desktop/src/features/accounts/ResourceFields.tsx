import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsRow } from '@/ui/SettingsGroup';
import styles from './fields.module.css';
import { cpuChoices, diskChoices, gigabytes, memoryChoices } from './resourceOptions';

export interface ResourceValues {
  cpus: number;
  memoryMib: number;
  diskGib: number;
}

export interface ResourceFieldsProps {
  value: ResourceValues;
  onChange: (patch: Partial<ResourceValues>) => void;
  /** Disks only grow: sizes below this are not offered. */
  minimumDiskGib?: number;
  /** A line under the disk's label, such as 「只能加大」. */
  diskDescription?: string;
}

/** CPU, memory, and disk for an account's Linux, as rows of a `SettingsGroup`. */
export function ResourceFields({
  value,
  onChange,
  minimumDiskGib,
  diskDescription,
}: ResourceFieldsProps) {
  const { t } = useTranslation();
  const cpuId = useId();
  const memoryId = useId();
  const diskId = useId();
  return (
    <>
      <SettingsRow label={t('accountForm.cpu')} labelId={cpuId}>
        <Select<number>
          aria-labelledby={cpuId}
          value={value.cpus}
          onChange={(cpus) => onChange({ cpus })}
          className={styles.control}
        >
          {cpuChoices(value.cpus).map((count) => (
            <SelectItem key={count} id={count} textValue={t('accountForm.cpuValue', { count })}>
              {t('accountForm.cpuValue', { count })}
            </SelectItem>
          ))}
        </Select>
      </SettingsRow>
      <SettingsRow label={t('accountForm.memory')} labelId={memoryId}>
        <Select<number>
          aria-labelledby={memoryId}
          value={value.memoryMib}
          onChange={(memoryMib) => onChange({ memoryMib })}
          className={styles.control}
        >
          {memoryChoices(value.memoryMib).map((mebibytes) => (
            <SelectItem
              key={mebibytes}
              id={mebibytes}
              textValue={t('resources.memoryValue', { gigabytes: gigabytes(mebibytes) })}
            >
              {t('resources.memoryValue', { gigabytes: gigabytes(mebibytes) })}
            </SelectItem>
          ))}
        </Select>
      </SettingsRow>
      <SettingsRow label={t('accountForm.disk')} labelId={diskId} description={diskDescription}>
        <Select<number>
          aria-labelledby={diskId}
          value={value.diskGib}
          onChange={(diskGib) => onChange({ diskGib })}
          className={styles.control}
        >
          {diskChoices(value.diskGib, minimumDiskGib).map((size) => (
            <SelectItem
              key={size}
              id={size}
              textValue={t('resources.diskValue', { gigabytes: size })}
            >
              {t('resources.diskValue', { gigabytes: size })}
            </SelectItem>
          ))}
        </Select>
      </SettingsRow>
    </>
  );
}
