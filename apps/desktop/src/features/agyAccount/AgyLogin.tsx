import { CircleAlert, CircleUser, KeyRound } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import styles from '@/features/codexAccount/AccountSignIns.module.css';
import type { InstanceView } from '@/ipc/types';
import { agyStage, agyStatusOf } from './agyModel';
import { agyProblemState, agyStanding, agyWho } from './agyText';

/** What an account's Antigravity is signed in with, on one line of its card. */
export function AgyLogin({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const stage = agyStage(view);
  const { signIn } = agyStatusOf(view);
  const who = agyWho(t, signIn);
  const standing = agyStanding(t, view, false);
  const wrong = stage === 'ended' ? standing.state : agyProblemState(t, view);
  const said = who ?? standing.title;
  const title = wrong ? `${said}${t('common.listSeparator')}${wrong.text}` : said;
  const Mark = wrong ? CircleAlert : signIn.kind === 'apiKey' ? KeyRound : CircleUser;
  return (
    <p
      className={styles.login}
      data-signed-in={who !== null || undefined}
      data-ended={Boolean(wrong) || undefined}
      title={title}
    >
      <Mark aria-hidden="true" />
      <span className={styles.who} aria-hidden="true">
        {said}
      </span>
      <span className="visually-hidden">{title}</span>
    </p>
  );
}
