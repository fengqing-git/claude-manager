import { Plus } from 'lucide-react';
import { type KeyboardEvent, type ReactNode, useState } from 'react';
import { Button, Dialog, DialogTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { PopoverSurface } from '@/ui/Popover';
import { Tooltip } from '@/ui/Tooltip';
import { MemberAvatar } from '../people/MemberAvatar';
import styles from './AddMember.module.css';
import { PRESET_IDS, PRESET_LOOK, type PresetId } from './presets';

const COLUMNS = 4;

function moveFocus(event: KeyboardEvent<HTMLElement>): void {
  const step = {
    ArrowRight: 1,
    ArrowLeft: -1,
    ArrowDown: COLUMNS,
    ArrowUp: -COLUMNS,
  }[event.key];
  if (step === undefined) return;
  const items = [...event.currentTarget.querySelectorAll<HTMLElement>('button')];
  const next = items[items.indexOf(document.activeElement as HTMLElement) + step];
  if (!next) return;
  event.preventDefault();
  next.focus();
}

/** The duties to choose from: a picture and a name each; what it is for shows on hover. */
export function PresetGrid({ onPick }: { onPick: (preset: PresetId) => void }) {
  const { t } = useTranslation();
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: the arrow keys move among its buttons.
    <div className={styles.grid} onKeyDown={moveFocus}>
      {PRESET_IDS.map((preset) => (
        <Tooltip key={preset} content={t(`crewLineup.preset.${preset}.tip`)} placement="bottom">
          <Button className={styles.preset} onPress={() => onPick(preset)}>
            <MemberAvatar
              project=""
              member={{ id: preset, avatar: { kind: 'icon', ...PRESET_LOOK[preset] } }}
              size={34}
            />
            <span className={styles.name}>{t(`crewLineup.preset.${preset}.name`)}</span>
          </Button>
        </Tooltip>
      ))}
    </div>
  );
}

/** 「＋」 and the duties behind it. */
export function AddMember({
  onPick,
  children,
  className,
  isDisabled,
}: {
  onPick: (preset: PresetId) => void;
  children?: ReactNode;
  className?: string;
  isDisabled?: boolean;
}) {
  const { t } = useTranslation();
  const [isOpen, setOpen] = useState(false);
  return (
    <DialogTrigger isOpen={isOpen} onOpenChange={setOpen}>
      <Button
        className={className ?? styles.round}
        aria-label={t('crewLineup.add')}
        isDisabled={isDisabled}
      >
        {children ?? <Plus aria-hidden="true" />}
      </Button>
      <PopoverSurface className={styles.popover} placement="bottom" data-crew-glass="">
        <Dialog className={styles.dialog} aria-label={t('crewLineup.add')}>
          <PresetGrid
            onPick={(preset) => {
              setOpen(false);
              onPick(preset);
            }}
          />
        </Dialog>
      </PopoverSurface>
    </DialogTrigger>
  );
}
