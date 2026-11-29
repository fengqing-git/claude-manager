import '@/features/teams/roles/teamColors.css';
import { ImageDown, ImagePlus, Upload } from 'lucide-react';
import { type CSSProperties, useId, useRef, useState } from 'react';
import { Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { usePictureDrop } from '@/features/accounts/avatar/usePictureDrop';
import { usePicturePaste } from '@/features/accounts/avatar/usePicturePaste';
import type { CroppedPicture } from '@/features/avatarCrop/AvatarCropSheet';
import { AvatarCropSheet } from '@/features/avatarCrop/AvatarCropSheet';
import { RoleAvatar } from '@/features/teams/roles/RoleAvatar';
import { ROLE_ICON_NAMES, RoleIconGlyph } from '@/features/teams/roles/roleIcons';
import type { TeamColor } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { TextField } from '@/ui/TextField';
import { MAX_ROLE_MONOGRAM_CHARS } from '../limits';
import styles from './AvatarPicker.module.css';
import { type AvatarKind, type DraftProblem, previewAvatar, type RoleDraft } from './roleDraft';
import { PICTURE_TYPES, type PictureProblem, previewOf, readRolePicture } from './rolePicture';

export const TEAM_COLORS: readonly TeamColor[] = [
  'violet',
  'blue',
  'teal',
  'green',
  'amber',
  'orange',
  'red',
  'pink',
  'indigo',
  'slate',
];

const KINDS: readonly AvatarKind[] = ['icon', 'text', 'image'];

/**
 * The role's face: one of the built-in pictures on a color, one or two characters on a color,
 * or a picture of the person's own, framed square. The preview shows it at its two sizes.
 */
export function AvatarPicker({
  team,
  draft,
  problem,
  onChange,
}: {
  team: string;
  draft: RoleDraft;
  problem?: DraftProblem;
  onChange: (patch: Partial<RoleDraft>) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className={styles.picker}>
      <Preview team={team} draft={draft} />
      <div className={styles.controls}>
        <SegmentedControl<AvatarKind>
          aria-label={t('teamsSettings.editor.avatar.kindLabel')}
          segments={KINDS.map((kind) => ({
            id: kind,
            label: t(`teamsSettings.editor.avatar.kinds.${kind}`),
          }))}
          value={draft.kind}
          onChange={(kind) => onChange({ kind })}
          className={styles.kinds}
        />
        {draft.kind === 'icon' && (
          <>
            <RadioGroup
              aria-label={t('teamsSettings.editor.avatar.icons')}
              orientation="horizontal"
              value={draft.icon}
              onChange={(icon) => onChange({ icon: icon as RoleDraft['icon'] })}
              className={styles.icons}
              style={tone(draft.color)}
            >
              {ROLE_ICON_NAMES.map((icon) => (
                <Radio
                  key={icon}
                  value={icon}
                  aria-label={t(`teamsSettings.editor.avatar.icon.${icon}`)}
                  className={styles.icon}
                >
                  <RoleIconGlyph icon={icon} size={19} />
                </Radio>
              ))}
            </RadioGroup>
            <Colors draft={draft} onChange={onChange} />
          </>
        )}
        {draft.kind === 'text' && (
          <>
            <TextField
              label={t('teamsSettings.editor.avatar.text')}
              description={t('teamsSettings.editor.avatar.textHint', {
                max: MAX_ROLE_MONOGRAM_CHARS,
              })}
              placeholder={t('teamsSettings.editor.avatar.textPlaceholder')}
              value={draft.text}
              onChange={(text) => onChange({ text })}
              errorMessage={problem ? t(`teamsSettings.editor.problems.${problem}`) : undefined}
              className={styles.textField}
            />
            <Colors draft={draft} onChange={onChange} />
          </>
        )}
        {draft.kind === 'image' && (
          <PictureUpload draft={draft} problem={problem} onChange={onChange} />
        )}
      </div>
    </div>
  );
}

function tone(color: TeamColor): CSSProperties {
  return {
    '--_ink': `var(--team-color-${color}-ink)`,
    '--_tint': `var(--team-color-${color}-tint)`,
  } as CSSProperties;
}

function Preview({ team, draft }: { team: string; draft: RoleDraft }) {
  const { t } = useTranslation();
  const avatar = previewAvatar(draft);
  const isEmptyImage = draft.kind === 'image' && !draft.chosen && !draft.storedVersion;
  const role = { id: 'draft', avatar };
  const picture = draft.kind === 'image' ? draft.chosen?.preview : undefined;
  return (
    <div className={styles.preview} aria-hidden="true">
      {isEmptyImage ? (
        <span className={styles.emptyLarge}>
          <ImagePlus />
        </span>
      ) : (
        <RoleAvatar
          team={team}
          role={role}
          size="xlarge"
          picture={picture}
          className={styles.large}
        />
      )}
      <span className={styles.smallLine}>
        {isEmptyImage ? (
          <span className={styles.emptySmall} />
        ) : (
          <RoleAvatar team={team} role={role} size="xs" picture={picture} />
        )}
        <span>{t('teamsSettings.editor.avatar.small')}</span>
      </span>
    </div>
  );
}

function Colors({
  draft,
  onChange,
}: {
  draft: RoleDraft;
  onChange: (patch: Partial<RoleDraft>) => void;
}) {
  const { t } = useTranslation();
  return (
    <RadioGroup
      aria-label={t('teamsSettings.editor.avatar.colors')}
      orientation="horizontal"
      value={draft.color}
      onChange={(color) => onChange({ color: color as TeamColor })}
      className={styles.colors}
    >
      {TEAM_COLORS.map((color) => (
        <Radio
          key={color}
          value={color}
          aria-label={t(`teamsSettings.editor.avatar.color.${color}`)}
          className={styles.swatch}
          style={{ '--_swatch': `var(--team-color-${color}-ink)` } as CSSProperties}
        />
      ))}
    </RadioGroup>
  );
}

/**
 * A picture from this computer: chosen, dropped on the window or pasted. Its type and size are
 * checked here first, then framed square; what is wrong is said under it in plain words.
 */
function PictureUpload({
  draft,
  problem,
  onChange,
}: {
  draft: RoleDraft;
  problem?: DraftProblem;
  onChange: (patch: Partial<RoleDraft>) => void;
}) {
  const { t } = useTranslation();
  const input = useRef<HTMLInputElement>(null);
  const well = useRef<HTMLButtonElement>(null);
  const [framing, setFraming] = useState<Awaited<ReturnType<typeof readRolePicture>> | null>(null);
  const [failure, setFailure] = useState<PictureProblem | null>(null);
  const hintId = useId();
  const errorId = useId();

  const take = async (file: Blob) => {
    setFailure(null);
    const read = await readRolePicture(file);
    if ('problem' in read) setFailure(read.problem);
    else setFraming(read);
  };
  const drop = usePictureDrop(
    well,
    (file) => void take(file),
    () => setFailure('unreadable'),
  );
  usePicturePaste(well, (file) => void take(file));

  const keep = async ({ image, rect }: CroppedPicture) => {
    if (!framing || 'problem' in framing) return;
    const preview = await previewOf(image, rect);
    onChange({ chosen: { picture: framing.picture, rect, preview } });
  };
  const shown = failure ?? (problem === 'pictureRequired' ? 'required' : null);
  const hasPicture = draft.chosen !== null || draft.storedVersion !== null;
  return (
    <div className={styles.upload}>
      <button
        ref={well}
        type="button"
        className={styles.well}
        data-armed={drop.isArmed || undefined}
        data-over={drop.isOver || undefined}
        data-invalid={shown ? '' : undefined}
        aria-describedby={shown ? `${hintId} ${errorId}` : hintId}
        onClick={() => input.current?.click()}
      >
        <span className={styles.wellMark} aria-hidden="true">
          {drop.isArmed ? <ImageDown /> : <Upload />}
        </span>
        <span className={styles.wellText}>
          <span className={styles.wellTitle}>
            {hasPicture
              ? t('teamsSettings.editor.avatar.image.replace')
              : t('teamsSettings.editor.avatar.image.choose')}
          </span>
          <span id={hintId} className={styles.wellHint}>
            {t('teamsSettings.editor.avatar.image.hint')}
          </span>
        </span>
      </button>
      <input
        ref={input}
        type="file"
        accept={PICTURE_TYPES}
        hidden
        onChange={(event) => {
          const [file] = event.currentTarget.files ?? [];
          event.currentTarget.value = '';
          if (file) void take(file);
        }}
      />
      {shown && (
        <p id={errorId} role="alert" className={styles.error}>
          {t(`teamsSettings.editor.avatar.image.problems.${shown}`)}
        </p>
      )}
      {hasPicture && !shown && (
        <Button
          size="small"
          variant="plain"
          className={styles.useIcon}
          onPress={() => onChange({ kind: 'icon', chosen: null })}
        >
          {t('teamsSettings.editor.avatar.image.useIcon')}
        </Button>
      )}
      {framing && !('problem' in framing) && (
        <AvatarCropSheet
          isOpen
          onOpenChange={(isOpen) => {
            if (!isOpen) setFraming(null);
          }}
          file={framing.picture.file}
          shape="roundedSquare"
          invalidHint={t('teamsSettings.editor.avatar.image.problems.undecodable')}
          onSave={keep}
        />
      )}
    </div>
  );
}
