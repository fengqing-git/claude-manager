import { Plus, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Input, TextField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewCapacity, CrewProject } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { IconButton } from '@/ui/IconButton';
import { useTyping } from '../lineup/editor/useTyping';
import type { CrewEdits } from '../lineup/edits/useCrewEdits';
import { charLength, MAX_CAPACITIES, MAX_NAME_CHARS, MAX_SEATS } from '../lineup/model/limits';
import { SeatsStepper } from '../lineup/SeatsStepper';
import styles from './ProjectSheet.module.css';
import { Section } from './Section';

const REST_MS = 500;

interface Row extends CrewCapacity {
  /** Kept while its name is typed. */
  key: number;
}

const fold = (name: string) => name.trim().toLowerCase();

/** The rows that can be kept: named, once each; the first of a name wins. */
export function keepable(rows: readonly CrewCapacity[]): CrewCapacity[] {
  const seen = new Set<string>();
  return rows.flatMap(({ name, limit }) => {
    const key = fold(name);
    if (key === '' || charLength(name.trim()) > MAX_NAME_CHARS || seen.has(key)) return [];
    seen.add(key);
    return [{ name: name.trim(), limit }];
  });
}

const isSame = (a: readonly CrewCapacity[], b: readonly CrewCapacity[]) =>
  a.length === b.length &&
  a.every((each, index) => each.name === b[index]?.name && each.limit === b[index]?.limit);

function CapacityRow({
  row,
  isTaken,
  autoFocus,
  onName,
  onLimit,
  onRemove,
}: {
  row: Row;
  isTaken: boolean;
  autoFocus: boolean;
  onName: (name: string) => void;
  onLimit: (limit: number) => void;
  onRemove: () => void;
}) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState(row.name);
  const { typed, composition } = useTyping(onName);
  const name = row.name || t('crewLineup.project.capacity');
  return (
    <div className={styles.row}>
      <TextField
        aria-label={t('crewLineup.project.capacityName')}
        value={draft}
        isInvalid={isTaken}
        autoFocus={autoFocus}
        className={styles.capacityName}
        onChange={(text) => {
          setDraft(text);
          typed(text);
        }}
      >
        <Input
          className={styles.capacityInput}
          placeholder={t('crewLineup.project.capacityPlaceholder')}
          {...composition}
        />
      </TextField>
      {isTaken && (
        <span className={styles.capacityProblem} role="alert">
          {t('crewLineup.project.capacityTaken')}
        </span>
      )}
      <SeatsStepper
        label={t('crewLineup.project.capacityLimit', { name })}
        value={row.limit}
        max={MAX_SEATS}
        onChange={onLimit}
      />
      <span className={styles.rowActions}>
        <IconButton
          label={t('crewLineup.project.removeCapacity', { name })}
          icon={<X />}
          size="small"
          onPress={onRemove}
        />
      </span>
    </div>
  );
}

/** How many tasks that need one scarce thing run at once (「建置 3」), kept as they are changed. */
export function CapacitiesSection({ project, edits }: { project: CrewProject; edits: CrewEdits }) {
  const { t } = useTranslation();
  const next = useRef(0);
  const asRows = (capacities: readonly CrewCapacity[]): Row[] =>
    capacities.map((each) => {
      next.current += 1;
      return { ...each, key: next.current };
    });
  const [rows, setRows] = useState<Row[]>(() => asRows(project.capacities));
  const [added, setAdded] = useState<number | null>(null);
  const sent = useRef<readonly CrewCapacity[]>(project.capacities);
  const timer = useRef<number | null>(null);
  const motion = useListMotion(rows, (row) => String(row.key));

  // Changed from elsewhere: the rows follow, unless that was this page's own word coming back.
  useEffect(() => {
    if (isSame(project.capacities, sent.current)) return;
    sent.current = project.capacities;
    setRows(
      project.capacities.map((each) => {
        next.current += 1;
        return { ...each, key: next.current };
      }),
    );
  }, [project.capacities]);

  const pending = useRef<readonly CrewCapacity[] | null>(null);
  const send = useRef(() => {});
  send.current = () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
    const capacities = pending.current;
    pending.current = null;
    if (!capacities || isSame(capacities, sent.current)) return;
    sent.current = capacities;
    void edits.update({ capacities: [...capacities] });
  };
  useEffect(() => () => send.current(), []);

  const change = (list: Row[]) => {
    setRows(list);
    pending.current = keepable(list);
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => send.current(), REST_MS);
  };
  const patch = (key: number, with_: Partial<CrewCapacity>) =>
    change(rows.map((row) => (row.key === key ? { ...row, ...with_ } : row)));
  const isTaken = (row: Row) =>
    fold(row.name) !== '' &&
    rows.findIndex((each) => fold(each.name) === fold(row.name)) !== rows.indexOf(row);

  return (
    <Section
      title={t('crewLineup.project.capacities')}
      about={t('crewLineup.project.capacitiesAbout')}
      action={
        <IconButton
          label={t('crewLineup.project.addCapacity')}
          icon={<Plus />}
          size="small"
          isDisabled={rows.length >= MAX_CAPACITIES}
          onPress={() => {
            next.current += 1;
            setAdded(next.current);
            setRows([...rows, { key: next.current, name: '', limit: 1 }]);
          }}
        />
      }
    >
      {rows.length > 0 && (
        <ul className={styles.list} {...motion.listProps}>
          {motion.entries.map((entry) => (
            <li key={entry.key} className={styles.item} {...motion.rowProps(entry)}>
              <CapacityRow
                row={entry.item}
                isTaken={isTaken(entry.item)}
                autoFocus={added === entry.item.key}
                onName={(name) => patch(entry.item.key, { name })}
                onLimit={(limit) => patch(entry.item.key, { limit })}
                onRemove={() => change(rows.filter((row) => row.key !== entry.item.key))}
              />
            </li>
          ))}
        </ul>
      )}
    </Section>
  );
}
