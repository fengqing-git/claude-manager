import { type CSSProperties, useEffect, useState } from 'react';
import { AppMark } from '@/app/AppMark';
import { MemberTile } from '@/features/crew/people/MemberTile';
import type { DeskNoticeSource } from '@/ipc/types';
import { Avatar } from '@/ui/Avatar';
import { classNames } from '@/ui/classNames';
import { type Pictures, pictureOf } from '../shell/pictures';
import styles from './Face.module.css';

export interface FaceProps {
  source: DeskNoticeSource;
  name: string;
  /** Its side, in pixels. */
  size: number;
  pictures: Pictures;
  className?: string;
}

/**
 * Whose a card is, by their own picture or initial: an account's rounded square, a member of the
 * crew's round face. Decorative: the name sits beside it, or in what holds it.
 */
export function Face({ size, className, ...props }: FaceProps) {
  return (
    <span
      className={classNames(styles.face, className)}
      style={{ '--_side': `${size}px` } as CSSProperties}
      data-round={props.source.member !== undefined || undefined}
      aria-hidden="true"
    >
      <Likeness size={size} {...props} />
    </span>
  );
}

function Likeness({ source, name, size, pictures }: Omit<FaceProps, 'className'>) {
  const picture = usePicture(source, pictures);
  const { member, account, plugin } = source;
  const avatar = member?.card?.avatar;
  if (avatar && (avatar.kind !== 'image' || picture)) {
    return (
      <MemberTile
        avatar={avatar}
        picture={picture ?? undefined}
        size={size}
        className={styles.member}
      />
    );
  }
  if (member) return <Avatar name={name} color="graphite" className={styles.avatar} />;
  if (account) {
    return <Avatar name={name} color={account.color} picture={picture} className={styles.avatar} />;
  }
  if (plugin) {
    return <Avatar name={name} color="graphite" picture={picture} className={styles.avatar} />;
  }
  return (
    <span className={styles.app}>
      <AppMark />
    </span>
  );
}

/** The picture of whoever a card is about, once it is there. */
function usePicture(source: DeskNoticeSource, pictures: Pictures): string | null {
  const wanted = pictureOf(source);
  const key = wanted?.key ?? null;
  const [loaded, setLoaded] = useState<{ key: string; picture: string | null } | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key names all of what is wanted.
  useEffect(() => {
    if (!wanted || pictures.now(wanted.key) !== null) return;
    let isWanted = true;
    void pictures.load(wanted).then((picture) => {
      if (isWanted) setLoaded({ key: wanted.key, picture });
    });
    return () => {
      isWanted = false;
    };
  }, [key, pictures]);
  if (key === null) return null;
  return loaded?.key === key ? loaded.picture : pictures.now(key);
}
