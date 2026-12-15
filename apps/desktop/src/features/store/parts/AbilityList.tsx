import {
  AppWindow,
  Bell,
  CircleDot,
  Folder,
  Gauge,
  Globe,
  Handshake,
  ListTodo,
  type LucideIcon,
  MessageSquareText,
  Plug,
  Route,
  Send,
  Server,
  Settings2,
  Share2,
  UserCog,
} from 'lucide-react';
import { Fragment, type ReactNode, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import type { PluginAbilities, PluginAbility } from '../types';
import styles from './AbilityList.module.css';

const ICONS: Record<string, LucideIcon> = {
  'accounts.read': Gauge,
  'chat.read': MessageSquareText,
  'crew.read': Handshake,
  'accounts.control': UserCog,
  'chat.send': Send,
  'crew.write': ListTodo,
  proxies: Route,
  folders: Folder,
  mcp: Plug,
  ssh: Server,
  browser: AppWindow,
  sharePages: Share2,
  settings: Settings2,
  notify: Bell,
  network: Globe,
};

const GROUPS = ['sees', 'does', 'connects'] as const;

/** The sentence, with the address it names set apart. */
function Sentence({ ability, hostOnly }: { ability: PluginAbility; hostOnly: boolean }) {
  const { host, text } = ability;
  if (!host) return text;
  if (hostOnly) return <code className={styles.host}>{host}</code>;
  const parts = text.split(host);
  return parts.map((part, index) => (
    // biome-ignore lint/suspicious/noArrayIndexKey: pieces of one fixed sentence.
    <Fragment key={index}>
      {index > 0 && <code className={styles.host}>{host}</code>}
      {part}
    </Fragment>
  ));
}

function Row({ ability, variant }: { ability: PluginAbility; variant: 'page' | 'panel' }) {
  const Icon = ICONS[ability.scope] ?? CircleDot;
  return (
    <li className={styles.row}>
      <span className={styles.tile} aria-hidden="true">
        <Icon />
      </span>
      <span className={styles.text}>
        <span className={styles.label}>
          <Sentence ability={ability} hostOnly={variant === 'panel'} />
        </span>
        {ability.why && <span className={styles.why}>{ability.why}</span>}
      </span>
    </li>
  );
}

export function hasAbilities(abilities: PluginAbilities): boolean {
  return GROUPS.some((group) => abilities[group].length > 0);
}

export interface AbilityListProps {
  abilities: PluginAbilities;
  /**
   * `page`: one list, as on a plugin's page. `panel`: under 「看得到」「會做」「會連線到」,
   * as the install panel says it once.
   */
  variant: 'page' | 'panel';
  className?: string;
}

/**
 * 「這個插件會做的事」: each ability as one plain sentence with the developer's reason under
 * it. Calm on purpose: no toggles, no warning words, every line the same weight.
 */
export function AbilityList({ abilities, variant, className }: AbilityListProps): ReactNode {
  const { t } = useTranslation();
  const baseId = useId();
  if (!hasAbilities(abilities)) {
    return <p className={classNames(styles.none, className)}>{t('store.abilities.none')}</p>;
  }
  if (variant === 'page') {
    return (
      <ul className={classNames(styles.rows, className)} data-variant={variant}>
        {GROUPS.flatMap((group) =>
          abilities[group].map((ability) => (
            <Row
              key={`${group}:${ability.scope}:${ability.host ?? ''}`}
              ability={ability}
              variant={variant}
            />
          )),
        )}
      </ul>
    );
  }
  return (
    <div className={classNames(styles.groups, className)}>
      {GROUPS.filter((group) => abilities[group].length > 0).map((group) => (
        <section key={group} className={styles.group} aria-labelledby={`${baseId}-${group}`}>
          <h3 id={`${baseId}-${group}`} className={styles.groupTitle}>
            {t(`store.abilities.${group}`)}
          </h3>
          <ul className={styles.rows} data-variant={variant}>
            {abilities[group].map((ability) => (
              <Row
                key={`${ability.scope}:${ability.host ?? ''}`}
                ability={ability}
                variant={variant}
              />
            ))}
          </ul>
        </section>
      ))}
    </div>
  );
}
