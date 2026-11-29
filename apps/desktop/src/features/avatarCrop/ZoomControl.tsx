import { ZoomIn, ZoomOut } from 'lucide-react';
import { Label, Slider, SliderThumb, SliderTrack } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { IconButton } from '@/ui/IconButton';
import styles from './AvatarCropSheet.module.css';
import { MAX_ZOOM, MIN_ZOOM } from './avatarCrop';
import { ZOOM_STEP } from './useCropGestures';

/** Zoom out, the zoom slider, zoom in. */
export function ZoomControl({
  zoom,
  isDisabled,
  onChange,
}: {
  zoom: number;
  isDisabled: boolean;
  onChange: (zoom: number) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className={styles.zoom}>
      <IconButton
        size="small"
        label={t('avatarCrop.zoomOut')}
        icon={<ZoomOut />}
        isDisabled={isDisabled || zoom <= MIN_ZOOM}
        onPress={() => onChange(zoom - ZOOM_STEP * 2)}
      />
      <Slider
        className={styles.slider}
        minValue={MIN_ZOOM}
        maxValue={MAX_ZOOM}
        step={0.01}
        value={zoom}
        isDisabled={isDisabled}
        formatOptions={{ style: 'percent', maximumFractionDigits: 0 }}
        onChange={onChange}
      >
        <Label className="visually-hidden">{t('avatarCrop.zoom')}</Label>
        <SliderTrack className={styles.track}>
          {({ state }) => (
            <>
              <span
                className={styles.fill}
                style={{ width: `${state.getThumbPercent(0) * 100}%` }}
              />
              <SliderThumb className={styles.thumb} />
            </>
          )}
        </SliderTrack>
      </Slider>
      <IconButton
        size="small"
        label={t('avatarCrop.zoomIn')}
        icon={<ZoomIn />}
        isDisabled={isDisabled || zoom >= MAX_ZOOM}
        onPress={() => onChange(zoom + ZOOM_STEP * 2)}
      />
    </div>
  );
}
