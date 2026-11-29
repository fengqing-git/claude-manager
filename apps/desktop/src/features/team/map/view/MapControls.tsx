import { ChevronLeft, Minus, Plus, Scan } from 'lucide-react';
import { Toolbar } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import styles from './MapControls.module.css';

const ICON = { size: 15, strokeWidth: 1.75, 'aria-hidden': true } as const;

/** Zoom and fit, in one quiet capsule at the map's lower right. */
export function MapControls({
  onZoomIn,
  onZoomOut,
  onFit,
}: {
  onZoomIn: () => void;
  onZoomOut: () => void;
  onFit: () => void;
}) {
  const { t } = useTranslation();
  return (
    <Toolbar aria-label={t('teamMap.controls.toolbar')} className={styles.zoom}>
      <IconButton
        label={t('teamMap.controls.zoomOut')}
        icon={<Minus {...ICON} />}
        size="small"
        tooltipPlacement="top"
        onPress={onZoomOut}
      />
      <IconButton
        label={t('teamMap.controls.fit')}
        icon={<Scan {...ICON} />}
        size="small"
        tooltipPlacement="top"
        onPress={onFit}
      />
      <IconButton
        label={t('teamMap.controls.zoomIn')}
        icon={<Plus {...ICON} />}
        size="small"
        tooltipPlacement="top"
        onPress={onZoomIn}
      />
    </Toolbar>
  );
}

/** Back from one goal to the whole map. */
export function BackControl({ onBack }: { onBack: () => void }) {
  const { t } = useTranslation();
  return (
    <div className={styles.back}>
      <Button
        variant="plain"
        size="small"
        icon={<ChevronLeft {...ICON} />}
        aria-label={t('teamMap.controls.backLabel')}
        onPress={onBack}
      >
        {t('teamMap.controls.back')}
      </Button>
    </div>
  );
}
