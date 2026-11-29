import type { TFunction } from 'i18next';
import {
  Box,
  CircleArrowDown,
  FileText,
  Folder,
  FolderLock,
  FolderSearch,
  FolderX,
  HardDrive,
  House,
  Monitor,
} from 'lucide-react';
import type { ReactNode } from 'react';
import { Header, type Key, ListBox, ListBoxItem, ListBoxSection } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { isWithin, parentPath } from '@/lib/paths';
import { Button } from '@/ui/Button';
import type { Platform } from '../protocol';
import styles from './PickerSidebar.module.css';
import { hostTrail, placeLabel } from './pickerNames';
import { isSamePath } from './pickerPaths';
import type { Location } from './pickerState';
import type { Place, PlaceKind, Places } from './pickerWire';

const PLACE_ICONS: Record<PlaceKind, ReactNode> = {
  home: <House />,
  desktop: <Monitor />,
  documents: <FileText />,
  downloads: <CircleArrowDown />,
  volume: <HardDrive />,
};

const LINUX_KEY = 'linux';
const computerKey = (path: string) => `computer:${path}`;
const sharedKey = (path: string) => `shared:${path}`;

export interface PickerSidebarProps {
  places: Places;
  platform: Platform;
  location: Location | null;
  onGo(location: Location): void;
  onBrowse(): void;
  isBrowsing: boolean;
}

/** The deepest of this computer's places that holds `path`. */
function placeHolding(places: Places, path: string): Place | undefined {
  return places.computer
    .filter((place) => isWithin(path, place.path))
    .sort((a, b) => b.path.length - a.path.length)[0];
}

/**
 * The sidebar's key for where the picker is, and the place it is somewhere inside of. Only the
 * place itself counts as selected, so choosing it again from deeper in goes back to its top.
 */
function current(places: Places, location: Location | null): { at?: string; within?: string } {
  if (!location) return {};
  if (location.section === 'linux') {
    const within = LINUX_KEY;
    return location.path === places.linuxHome ? { at: within, within } : { within };
  }
  if (location.section === 'shared' && location.root) {
    const within = sharedKey(location.root);
    return isSamePath(location.path, location.root) ? { at: within, within } : { within };
  }
  const place = placeHolding(places, location.path);
  if (!place) return {};
  const within = computerKey(place.path);
  return isSamePath(location.path, place.path) ? { at: within, within } : { within };
}

export function PickerSidebar({
  places,
  platform,
  location,
  onGo,
  onBrowse,
  isBrowsing,
}: PickerSidebarProps) {
  const { t } = useTranslation();
  const { at, within } = current(places, location);
  const unavailable = places.shared
    .filter((place) => !place.available)
    .map((place) => sharedKey(place.path));

  const onSelectionChange = (keys: Set<Key> | 'all') => {
    if (keys === 'all') return;
    const [key] = [...keys];
    if (typeof key !== 'string') return;
    if (key === LINUX_KEY) {
      onGo({ section: 'linux', path: places.linuxHome, root: null });
    } else if (key.startsWith('shared:')) {
      const path = key.slice('shared:'.length);
      onGo({ section: 'shared', path, root: path });
    } else if (key.startsWith('computer:')) {
      onGo({ section: 'computer', path: key.slice('computer:'.length), root: null });
    }
  };

  return (
    <nav className={styles.sidebar} aria-label={t('desktopPicker.places.label')}>
      <ListBox
        aria-label={t('desktopPicker.places.label')}
        className={styles.list}
        selectionMode="single"
        disallowEmptySelection={at !== undefined}
        selectedKeys={at ? [at] : []}
        disabledKeys={unavailable}
        onSelectionChange={onSelectionChange}
      >
        {places.computer.length > 0 && (
          <ListBoxSection className={styles.section}>
            <Header className={styles.heading}>{t('desktopPicker.places.computer')}</Header>
            {places.computer.map((place) => {
              const label = placeLabel(place, platform, t);
              const key = computerKey(place.path);
              return (
                <PlaceItem
                  key={key}
                  id={key}
                  label={label}
                  icon={PLACE_ICONS[place.kind]}
                  isWithin={within === key}
                />
              );
            })}
          </ListBoxSection>
        )}
        {places.shared.length > 0 && (
          <ListBoxSection className={styles.section}>
            <Header className={styles.heading}>{t('desktopPicker.places.shared')}</Header>
            {places.shared.map((place) => {
              const key = sharedKey(place.path);
              const where = sharedDetail(place, places, platform, t);
              return (
                <PlaceItem
                  key={key}
                  id={key}
                  label={place.name}
                  detail={where}
                  title={place.available ? hostTrail(place.path, places, platform, t) : undefined}
                  icon={
                    !place.available ? <FolderX /> : place.readOnly ? <FolderLock /> : <Folder />
                  }
                  isWithin={within === key}
                />
              );
            })}
          </ListBoxSection>
        )}
        <ListBoxSection className={styles.section}>
          <Header className={styles.heading}>{t('desktopPicker.places.linux')}</Header>
          <PlaceItem
            id={LINUX_KEY}
            label={t('desktopPicker.places.linuxHome')}
            title={places.linuxHome}
            icon={<Box />}
            isWithin={within === LINUX_KEY}
          />
        </ListBoxSection>
      </ListBox>
      <div className={styles.foot}>
        <Button
          variant="plain"
          size="small"
          icon={<FolderSearch />}
          className={styles.browse}
          isPending={isBrowsing}
          onPress={onBrowse}
        >
          {t(
            platform === 'windows'
              ? 'desktopPicker.toolbar.windows.browse'
              : 'desktopPicker.toolbar.browse',
          )}
        </Button>
      </div>
    </nav>
  );
}

/** A shared folder's second line: why it cannot be used, or where it is on this computer. */
function sharedDetail(
  place: Places['shared'][number],
  places: Places,
  platform: Platform,
  t: TFunction,
): string {
  if (!place.available) return t('desktopPicker.places.unavailable');
  const where = hostTrail(parentPath(place.path), places, platform, t);
  return place.readOnly ? `${t('desktopPicker.places.readOnly')} · ${where}` : where;
}

interface PlaceItemProps {
  id: string;
  label: string;
  detail?: string;
  title?: string;
  icon: ReactNode;
  isWithin: boolean;
}

function PlaceItem({ id, label, detail, title, icon, isWithin }: PlaceItemProps) {
  return (
    <ListBoxItem
      id={id}
      textValue={detail ? `${label}, ${detail}` : label}
      className={styles.item}
      data-within={isWithin || undefined}
      data-two-line={detail ? true : undefined}
    >
      <span className={styles.icon} aria-hidden="true">
        {icon}
      </span>
      <span className={styles.text} title={title}>
        <span className={styles.label}>{label}</span>
        {detail && <span className={styles.detail}>{detail}</span>}
      </span>
    </ListBoxItem>
  );
}
