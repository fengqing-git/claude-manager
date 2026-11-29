import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { apiError, toApiError } from '@/ipc/errors';
import type { ApiError } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import styles from './AvatarCropSheet.module.css';
import {
  type CropFrame,
  type CropRect,
  type CropState,
  cropRect,
  displaySize,
  initialState,
  MIN_ZOOM,
  squareWithin,
  zoomTo,
} from './avatarCrop';
import { useCropGestures } from './useCropGestures';
import { ZoomControl } from './ZoomControl';

/** Matches `.viewport` in the stylesheet. */
const VIEWPORT = 240;

/** The avatar's outline, which the mask shows: a person's circle, an account's rounded square. */
export type CropShape = 'circle' | 'roundedSquare';

export interface CroppedPicture {
  /** The picture as the sheet loaded it. */
  image: HTMLImageElement;
  /** The chosen square, in the picture's own pixels (as `naturalWidth` counts them). */
  rect: CropRect;
}

export interface AvatarCropSheetProps extends ModalProps {
  file: Blob;
  shape: CropShape;
  /** Keeps the chosen square; the sheet closes once it resolves and shows what it throws. */
  onSave: (picture: CroppedPicture) => Promise<unknown>;
  /** What can be used instead, for `avatar_invalid`, where the rules differ from the catalog's. */
  invalidHint?: string;
}

/** Frames a picture for an avatar: drag to move it, zoom to fill the shape. */
export function AvatarCropSheet({
  file,
  shape,
  onSave,
  invalidHint,
  ...props
}: AvatarCropSheetProps) {
  const { t } = useTranslation();
  const keysId = useId();
  const [viewport, setViewport] = useState<HTMLDivElement | null>(null);
  const image = useRef<HTMLImageElement>(null);
  const [url, setUrl] = useState<string | null>(null);
  const [frame, setFrame] = useState<CropFrame | null>(null);
  const [crop, setCrop] = useState<CropState>({ zoom: MIN_ZOOM, x: 0, y: 0 });
  const [error, setError] = useState<ApiError | null>(null);
  const [isSaving, setSaving] = useState(false);

  // Made and revoked by the same effect, so a remount never shows a revoked address.
  useEffect(() => {
    const next = URL.createObjectURL(file);
    setUrl(next);
    return () => URL.revokeObjectURL(next);
  }, [file]);

  const onLoad = () => {
    const element = image.current;
    if (!element || element.naturalWidth === 0 || element.naturalHeight === 0) return;
    const next = { viewport: VIEWPORT, width: element.naturalWidth, height: element.naturalHeight };
    setFrame(next);
    setCrop(initialState(next));
  };

  const isUnusable = error?.code === 'avatar_invalid';
  const submit = async () => {
    const element = image.current;
    if (!frame || !element || isSaving || isUnusable) return;
    setError(null);
    setSaving(true);
    try {
      await onSave({ image: element, rect: squareWithin(frame, cropRect(frame, crop)) });
      props.onOpenChange(false);
    } catch (failure) {
      setError(toApiError(failure));
    } finally {
      setSaving(false);
    }
  };

  const gestures = useCropGestures(viewport, {
    frame,
    crop,
    setCrop,
    onSubmit: () => void submit(),
  });

  const size = frame ? displaySize(frame, crop.zoom) : null;
  return (
    <Sheet
      {...props}
      size="small"
      title={t('avatarCrop.title')}
      isDismissable={false}
      footer={(close) => (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            isDisabled={!frame || isUnusable}
            isPending={isSaving}
            onPress={() => void submit()}
          >
            {t('common.save')}
          </Button>
        </>
      )}
    >
      <div className={styles.body}>
        {/* biome-ignore lint/a11y/useSemanticElements: a draggable area, not a set of form fields */}
        <div
          ref={setViewport}
          className={styles.viewport}
          role="group"
          // biome-ignore lint/a11y/noNoninteractiveTabindex: the arrow keys move the picture
          tabIndex={0}
          aria-label={t('avatarCrop.area')}
          aria-describedby={keysId}
          data-ready={frame ? true : undefined}
          {...gestures}
        >
          {url && (
            <img
              ref={image}
              className={styles.picture}
              src={url}
              alt=""
              draggable={false}
              onLoad={onLoad}
              onError={() => setError(apiError('avatar_invalid', 'the picture could not be read'))}
              style={
                size
                  ? {
                      width: size.width,
                      height: size.height,
                      transform: `translate(${crop.x}px, ${crop.y}px)`,
                    }
                  : undefined
              }
            />
          )}
          <span className={styles.mask} data-shape={shape} aria-hidden="true" />
          {!frame && !error && (
            <span className={styles.loading}>
              <Spinner label={t('common.loading')} />
            </span>
          )}
        </div>
        <p id={keysId} className="visually-hidden">
          {t('avatarCrop.keys')}
        </p>
        <ZoomControl
          zoom={crop.zoom}
          isDisabled={!frame}
          onChange={(zoom) => frame && setCrop(zoomTo(frame, crop, zoom))}
        />
        {error && (
          <ErrorNotice
            error={error}
            hint={isUnusable ? invalidHint : undefined}
            className={styles.error}
          />
        )}
      </div>
    </Sheet>
  );
}
