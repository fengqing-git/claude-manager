import { Info } from 'lucide-react';
import { type ChangeEvent, startTransition, useId, useOptimistic, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { PICTURE_ACCEPT } from '@/features/accounts/avatar/pictureFile';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { BLUR_RANGE, DIM_RANGE, useWallpaper } from '@/features/wallpaper/useWallpaper';
import { useWallpaperIntake } from '@/features/wallpaper/useWallpaperIntake';
import { WallpaperPreview } from '@/features/wallpaper/WallpaperPreview';
import { useWallpaperDraft } from '@/features/wallpaper/wallpaperDraft';
import { useUpdatePreferences } from '@/ipc/mutations';
import type { WallpaperFit } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Button } from '@/ui/Button';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Slider } from '@/ui/Slider';
import shared from './settings.module.css';
import styles from './WallpaperGroup.module.css';

/**
 * 「桌布」: one picture behind the whole window, for every window of the app. It is kept as soon as
 * it is chosen, dropped or pasted; the sliders preview while dragged and save when let go.
 */
export function WallpaperGroup() {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const look = useWallpaper();
  const preview = useRef<HTMLButtonElement>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const intake = useWallpaperIntake(preview);
  const { preview: previewDraft, settle } = useWallpaperDraft();
  const update = useUpdatePreferences({ onError: (error) => showError(error) });
  // The chosen fit shows at once; a refused one goes back once saving ends.
  const [fit, showFit] = useOptimistic(look.fit);
  const chooseFit = (next: WallpaperFit) =>
    startTransition(async () => {
      showFit(next);
      await update.mutateAsync({ wallpaper: { fit: next } }).catch(() => undefined);
    });
  const fitLabel = useId();
  const dimDescription = useId();
  const hasPicture = look.version !== null;

  const choose = () => fileInput.current?.click();
  const onPick = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    // The same file can be chosen again after cancelling.
    event.target.value = '';
    if (file) intake.take(file);
  };
  const save = (key: 'dim' | 'blur', value: number) =>
    update.mutate({ wallpaper: { [key]: value } }, { onSettled: () => settle(key, value) });

  return (
    <SettingsGroup
      title={t('settings.appearance.wallpaper.title')}
      footer={
        !hasPicture ? undefined : look.isHeldBack ? (
          <span className={styles.note}>
            <Info aria-hidden="true" />
            {t('settings.appearance.wallpaper.heldBack')}
          </span>
        ) : (
          t('settings.appearance.wallpaper.readable')
        )
      }
    >
      <SettingsRow>
        <div className={styles.chooser}>
          <WallpaperPreview
            look={look}
            drop={intake.drop}
            isSaving={intake.isSaving}
            label={t('settings.appearance.wallpaper.previewLabel')}
            previewRef={preview}
            onPress={choose}
          />
          <div className={styles.side}>
            <p className={styles.hint} data-armed={intake.drop.isArmed || undefined}>
              {intake.drop.isArmed
                ? t('settings.appearance.wallpaper.dropHint')
                : t('settings.appearance.wallpaper.hint')}
            </p>
            <div className={styles.actions}>
              <Button size="small" onPress={choose} isDisabled={intake.isSaving}>
                {hasPicture
                  ? t('settings.appearance.wallpaper.change')
                  : t('settings.appearance.wallpaper.choose')}
              </Button>
              {hasPicture && (
                <Button
                  size="small"
                  aria-label={t('settings.appearance.wallpaper.removeLabel')}
                  isPending={intake.isRemoving}
                  isDisabled={intake.isSaving}
                  onPress={intake.remove}
                >
                  {t('settings.appearance.wallpaper.remove')}
                </Button>
              )}
            </div>
            <input ref={fileInput} type="file" accept={PICTURE_ACCEPT} hidden onChange={onPick} />
          </div>
        </div>
      </SettingsRow>
      <Collapse isOpen={Boolean(intake.problem)} className={shared.revealed}>
        {intake.problem && (
          <SettingsRow>
            <ErrorNotice
              error={intake.problem}
              hint={
                intake.problem.code === 'avatar_invalid'
                  ? t('settings.appearance.wallpaper.rules')
                  : undefined
              }
            />
          </SettingsRow>
        )}
      </Collapse>
      <Collapse isOpen={hasPicture} className={shared.revealed}>
        {hasPicture && (
          <>
            <SettingsRow
              label={t('settings.appearance.wallpaper.dim')}
              description={t('settings.appearance.wallpaper.dimDescription')}
              descriptionId={dimDescription}
            >
              <Slider
                label={t('settings.appearance.wallpaper.dim')}
                aria-describedby={dimDescription}
                value={look.dim / 100}
                minValue={DIM_RANGE.min / 100}
                maxValue={DIM_RANGE.max / 100}
                step={0.01}
                formatOptions={{ style: 'percent', maximumFractionDigits: 0 }}
                onChange={(value) => previewDraft({ dim: Math.round(value * 100) })}
                onChangeEnd={(value) => save('dim', Math.round(value * 100))}
              />
            </SettingsRow>
            <SettingsRow label={t('settings.appearance.wallpaper.blur')}>
              <Slider
                label={t('settings.appearance.wallpaper.blur')}
                value={look.blur}
                minValue={BLUR_RANGE.min}
                maxValue={BLUR_RANGE.max}
                output={(value) => t('settings.appearance.wallpaper.blurValue', { value })}
                onChange={(value) => previewDraft({ blur: value })}
                onChangeEnd={(value) => save('blur', value)}
              />
            </SettingsRow>
            <SettingsRow label={t('settings.appearance.wallpaper.fit')} labelId={fitLabel}>
              <SegmentedControl<WallpaperFit>
                aria-labelledby={fitLabel}
                value={fit}
                onChange={chooseFit}
                segments={[
                  { id: 'fill', label: t('settings.appearance.wallpaper.fitFill') },
                  { id: 'fit', label: t('settings.appearance.wallpaper.fitFit') },
                  { id: 'center', label: t('settings.appearance.wallpaper.fitCenter') },
                ]}
              />
            </SettingsRow>
          </>
        )}
      </Collapse>
    </SettingsGroup>
  );
}
