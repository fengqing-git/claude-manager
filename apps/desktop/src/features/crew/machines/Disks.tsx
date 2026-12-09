import { TriangleAlert } from 'lucide-react';
import { type CSSProperties, useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewDisk, CrewMachines } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { InfoTip } from '../ui/InfoTip';
import styles from './Disks.module.css';
import machines from './Machines.module.css';

interface Place {
  key: string;
  name: string;
  disks: readonly CrewDisk[];
}

/** Below this the fill would vanish into the track's rounded end. */
const LEAST_SHOWN = 3;

function usedPercent(disk: CrewDisk): number | null {
  if (!disk.totalBytes) return null;
  const used = (1 - disk.freeBytes / disk.totalBytes) * 100;
  return used <= 0 ? 0 : Math.min(100, Math.max(LEAST_SHOWN, used));
}

function Disk({ disk }: { disk: CrewDisk }) {
  const { t } = useTranslation();
  const format = useFormat();
  const free = format.bytes(disk.freeBytes);
  const total = disk.totalBytes ? format.bytes(disk.totalBytes) : null;
  const used = usedPercent(disk);
  const said = [
    total
      ? t('crewPanels.disks.saidOf', { name: disk.name, free, total })
      : t('crewPanels.disks.said', { name: disk.name, free }),
    disk.hasProject && t('crewPanels.disks.project'),
    disk.isNetwork && t('crewPanels.disks.network'),
    disk.isLow && t('crewPanels.disks.lowSaid'),
  ].filter(Boolean);
  return (
    <li className={styles.disk} data-low={disk.isLow || undefined} title={disk.path}>
      <span className="visually-hidden">{said.join(t('crewPanels.disks.join'))}</span>
      <span className={styles.who} aria-hidden="true">
        <span className={styles.name}>{disk.name}</span>
        {disk.hasProject && <span className={styles.tag}>{t('crewPanels.disks.project')}</span>}
        {disk.isNetwork && <span className={styles.tag}>{t('crewPanels.disks.network')}</span>}
      </span>
      <span
        className={styles.track}
        data-unknown={used === null || undefined}
        style={{ '--_used': `${used ?? 0}%` } as CSSProperties}
        aria-hidden="true"
      >
        <span className={styles.fill} />
      </span>
      <span className={styles.figure} aria-hidden="true">
        {disk.isLow && <TriangleAlert className={styles.warn} />}
        <span className={styles.free}>{t('crewPanels.disks.free', { size: free })}</span>
        {total && <span className={styles.total}>{t('crewPanels.disks.of', { total })}</span>}
      </span>
    </li>
  );
}

function Group({ place }: { place: Place }) {
  const nameId = useId();
  return (
    <div className={styles.place}>
      <h4 id={nameId} className={styles.placeName}>
        {place.name}
      </h4>
      <ul className={styles.disks} aria-labelledby={nameId}>
        {place.disks.map((disk) => (
          // The daemon sends each mount point, and each name of a machine's, once.
          <Disk key={disk.path ?? disk.name} disk={disk} />
        ))}
      </ul>
    </div>
  );
}

/**
 * 磁碟空間: this computer's volumes, the project's first, then the disks the status command
 * reports of each machine. A nearly full one turns amber; the lead hears of those the work lands
 * on, and nothing waits.
 */
export function Disks({ data }: { data: CrewMachines }) {
  const { t } = useTranslation();
  const titleId = useId();
  const places: Place[] = [
    { key: 'here', name: t('crewPanels.disks.here'), disks: data.disks ?? [] },
    ...data.machines.map((machine, index) => ({
      key: `${index}:${machine.name}`,
      name: machine.name,
      disks: machine.disks ?? [],
    })),
  ].filter((place) => place.disks.length > 0);
  if (places.length === 0) return null;
  const low = places.reduce(
    (count, place) => count + place.disks.filter((disk) => disk.isLow).length,
    0,
  );
  return (
    <section className={machines.section} aria-labelledby={titleId}>
      <div className={machines.head}>
        <h3 id={titleId} className={machines.title}>
          {t('crewPanels.disks.title')}
        </h3>
        {low > 0 && (
          <span className={styles.lowCount}>{t('crewPanels.disks.lowCount', { count: low })}</span>
        )}
        <InfoTip label={t('crewPanels.disks.about')}>
          <span>{t('crewPanels.disks.rule')}</span>
          <span>{t('crewPanels.disks.others')}</span>
        </InfoTip>
      </div>
      <div className={styles.places}>
        {places.map((place) => (
          <Group key={place.key} place={place} />
        ))}
      </div>
    </section>
  );
}
