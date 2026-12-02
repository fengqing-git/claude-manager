import { ChevronLeft, ImageDown, ImagePlus } from 'lucide-react';
import { type CSSProperties, useRef, useState } from 'react';
import { Button, Input, Radio, RadioGroup, TextField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { Picture } from '@/features/accounts/avatar/pictureFile';
import { PICTURE_ACCEPT } from '@/features/accounts/avatar/pictureFile';
import { usePictureDrop } from '@/features/accounts/avatar/usePictureDrop';
import { usePicturePaste } from '@/features/accounts/avatar/usePicturePaste';
import { AvatarCropSheet, type CroppedPicture } from '@/features/avatarCrop/AvatarCropSheet';
import type { CrewMember, TeamColor, TeamRoleAvatar, TeamRoleIcon } from '@/ipc/types';
import { MemberAvatar } from '../../people/MemberAvatar';
import { MEMBER_ICON_NAMES, MemberIconGlyph } from '../../people/memberIcons';
import type { CrewEdits } from '../edits/useCrewEdits';
import { MAX_MONOGRAM_CHARS } from '../model/limits';
import styles from './LookPanel.module.css';
import { imageParams, type PictureProblem, readMemberPicture } from './memberPicture';
import { useTyping } from './useTyping';

const COLORS: readonly TeamColor[] = [
  'violet',
  'indigo',
  'blue',
  'teal',
  'green',
  'amber',
  'orange',
  'red',
  'pink',
  'slate',
];

const colorOf = (avatar: TeamRoleAvatar): TeamColor =>
  avatar.kind === 'image' ? 'blue' : avatar.color;

/** A picture of the person's own: chosen, dropped on the window or pasted, then framed square. */
function PictureButton({ member, edits }: { member: CrewMember; edits: CrewEdits }) {
  const { t } = useTranslation();
  const input = useRef<HTMLInputElement>(null);
  const well = useRef<HTMLButtonElement>(null);
  const [framing, setFraming] = useState<Picture | null>(null);
  const [problem, setProblem] = useState<PictureProblem | null>(null);
  const take = async (file: Blob) => {
    setProblem(null);
    const read = await readMemberPicture(file);
    if ('problem' in read) setProblem(read.problem);
    else setFraming(read.picture);
  };
  const drop = usePictureDrop(
    well,
    (file) => void take(file),
    () => setProblem('unreadable'),
  );
  usePicturePaste(well, (file) => void take(file));
  const keep = async ({ image, rect }: CroppedPicture) => {
    if (!framing) return;
    const answer = await edits.setImage({
      member: member.id,
      ...(await imageParams(framing, image, rect)),
    });
    if (!answer) setProblem('refused');
  };
  return (
    <>
      <Button
        ref={well}
        className={styles.picture}
        data-armed={drop.isArmed || undefined}
        data-over={drop.isOver || undefined}
        onPress={() => input.current?.click()}
      >
        {drop.isArmed ? <ImageDown aria-hidden="true" /> : <ImagePlus aria-hidden="true" />}
        {t(
          member.avatar.kind === 'image'
            ? 'crewLineup.look.otherPicture'
            : 'crewLineup.look.picture',
        )}
      </Button>
      <input
        ref={input}
        type="file"
        accept={PICTURE_ACCEPT}
        hidden
        onChange={(event) => {
          const [file] = event.currentTarget.files ?? [];
          event.currentTarget.value = '';
          if (file) void take(file);
        }}
      />
      {problem && (
        <p role="alert" className={styles.problem}>
          {t(`crewLineup.look.problem.${problem}`)}
        </p>
      )}
      {framing && (
        <AvatarCropSheet
          isOpen
          onOpenChange={(isOpen) => {
            if (!isOpen) setFraming(null);
          }}
          file={framing.file}
          shape="roundedSquare"
          invalidHint={t('crewLineup.look.problem.undecodable')}
          onSave={keep}
        />
      )}
    </>
  );
}

/** One or two characters on the color; emptied, the icon is back. */
function Monogram({
  avatar,
  color,
  icon,
  onSet,
}: {
  avatar: TeamRoleAvatar;
  color: TeamColor;
  icon: TeamRoleIcon;
  onSet: (avatar: TeamRoleAvatar) => void;
}) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState<string | null>(null);
  const { typed, composition } = useTyping((value) => {
    const text = Array.from(value.trim()).slice(0, MAX_MONOGRAM_CHARS).join('');
    if (text !== '') onSet({ kind: 'text', text, color });
    else if (avatar.kind === 'text') onSet({ kind: 'icon', icon, color });
  });
  return (
    <TextField
      aria-label={t('crewLineup.look.text')}
      value={draft ?? (avatar.kind === 'text' ? avatar.text : '')}
      onChange={(text) => {
        setDraft(text);
        typed(text);
      }}
      onBlur={() => setDraft(null)}
      className={styles.textField}
    >
      <Input className={styles.text} placeholder={t('crewLineup.look.text')} {...composition} />
    </TextField>
  );
}

/** The card's look: a picture on a color, one or two characters, or a picture of one's own. */
export function LookPanel({
  project,
  member,
  edits,
  onBack,
}: {
  project: string;
  member: CrewMember;
  edits: CrewEdits;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const { avatar } = member;
  const color = colorOf(avatar);
  // The color goes on under another picture, so trying one loses nothing.
  const lastIcon = useRef<TeamRoleIcon>(avatar.kind === 'icon' ? avatar.icon : 'code');
  const set = (next: TeamRoleAvatar) => edits.patch(member.id, { avatar: next });
  const recolor = (next: TeamColor) =>
    set(
      avatar.kind === 'text'
        ? { ...avatar, color: next }
        : {
            kind: 'icon',
            icon: avatar.kind === 'icon' ? avatar.icon : lastIcon.current,
            color: next,
          },
    );
  return (
    <div
      className={styles.panel}
      style={
        {
          '--_ink': `var(--member-${color}-ink)`,
          '--_tint': `var(--member-${color}-tint)`,
        } as CSSProperties
      }
    >
      <header className={styles.head}>
        <Button
          autoFocus
          className={styles.back}
          aria-label={t('crewLineup.editor.back')}
          onPress={onBack}
        >
          <ChevronLeft aria-hidden="true" />
        </Button>
        <MemberAvatar project={project} member={member} size={30} />
        <span className={styles.title}>{member.name}</span>
      </header>
      <RadioGroup
        aria-label={t('crewLineup.look.icons')}
        orientation="horizontal"
        value={avatar.kind === 'icon' ? avatar.icon : null}
        onChange={(icon) => {
          lastIcon.current = icon as TeamRoleIcon;
          set({ kind: 'icon', icon: icon as TeamRoleIcon, color });
        }}
        className={styles.icons}
      >
        {MEMBER_ICON_NAMES.map((icon) => (
          <Radio
            key={icon}
            value={icon}
            aria-label={t(`crewLineup.look.icon.${icon}`)}
            className={styles.icon}
          >
            <MemberIconGlyph icon={icon} size={18} />
          </Radio>
        ))}
      </RadioGroup>
      <RadioGroup
        aria-label={t('crewLineup.look.colors')}
        orientation="horizontal"
        value={avatar.kind === 'image' ? null : color}
        onChange={(next) => recolor(next as TeamColor)}
        className={styles.colors}
      >
        {COLORS.map((each) => (
          <Radio
            key={each}
            value={each}
            aria-label={t(`crewLineup.look.color.${each}`)}
            className={styles.swatch}
            style={{ '--_swatch': `var(--member-${each}-ink)` } as CSSProperties}
          />
        ))}
      </RadioGroup>
      <div className={styles.own}>
        <Monogram avatar={avatar} color={color} icon={lastIcon.current} onSet={set} />
        <PictureButton member={member} edits={edits} />
      </div>
    </div>
  );
}
