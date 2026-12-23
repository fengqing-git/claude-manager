import { useParams } from '@tanstack/react-router';
import {
  Archive,
  Bell,
  Hammer,
  Info,
  KeyRound,
  Link2,
  MessagesSquare,
  Mic,
  Package,
  Palette,
  Puzzle,
  ShieldCheck,
  SlidersHorizontal,
  Smartphone,
  SquareTerminal,
} from 'lucide-react';
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { GrantSettings } from '@/features/grants/GrantSettings';
import { useHasGrants } from '@/features/grants/useGrants';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { UserAvatar } from '@/features/membership/UserAvatar';
import { PhoneRemoteSettings } from '@/features/phoneRemote/PhoneRemoteSettings';
import { DeveloperSettings } from '@/features/plugins/developer/DeveloperSettings';
import { offersDevMode, useDevStatus } from '@/features/plugins/developer/useDevStatus';
import { PluginSettings, useSettingsPluginPages } from '@/features/plugins/frame/PluginSettings';
import { useIsStoreClosed } from '@/features/plugins/useIsStoreClosed';
import { useStoreStatus } from '@/features/store/data/useStoreStatus';
import { useAuthStatus } from '@/ipc/queries';
import { canAnimate, motionDuration } from '@/lib/motion/tokens';
import { PageHeader } from '@/ui/PageHeader';
import { PageLayout } from '@/ui/PageLayout';
import styles from './SettingsPage.module.css';
import { isSettingsSection, SETTINGS_SECTIONS, type SettingsSection } from './sections';
import { AboutSettings } from './sections/AboutSettings';
import { AppearanceSettings } from './sections/AppearanceSettings';
import { AccountSettings } from './sections/account/AccountSettings';
import { BackupSettings } from './sections/BackupSettings';
import { CommandsSettings } from './sections/CommandsSettings';
import { ComponentsSettings } from './sections/ComponentsSettings';
import { ConversationsSettings } from './sections/ConversationsSettings';
import { GeneralSettings } from './sections/GeneralSettings';
import { NotificationsSettings } from './sections/notifications/NotificationsSettings';
import { SharePagesSettings } from './sections/SharePagesSettings';
import { SshSettings } from './sections/SshSettings';
import { VoiceSettings } from './sections/voice/VoiceSettings';

type Hue = 'blue' | 'purple' | 'pink' | 'green' | 'orange' | 'teal' | 'graphite';

const ICONS: Record<Exclude<SettingsSection, 'account'>, { icon: ReactNode; hue: Hue }> = {
  general: { icon: <SlidersHorizontal />, hue: 'graphite' },
  appearance: { icon: <Palette />, hue: 'blue' },
  notifications: { icon: <Bell />, hue: 'pink' },
  voice: { icon: <Mic />, hue: 'orange' },
  commands: { icon: <SquareTerminal />, hue: 'purple' },
  ssh: { icon: <KeyRound />, hue: 'teal' },
  phone: { icon: <Smartphone />, hue: 'blue' },
  conversations: { icon: <MessagesSquare />, hue: 'green' },
  sharePages: { icon: <Link2 />, hue: 'pink' },
  components: { icon: <Package />, hue: 'orange' },
  plugins: { icon: <Puzzle />, hue: 'purple' },
  grants: { icon: <ShieldCheck />, hue: 'green' },
  backup: { icon: <Archive />, hue: 'teal' },
  developer: { icon: <Hammer />, hue: 'blue' },
  about: { icon: <Info />, hue: 'graphite' },
};

const CONTENT: Record<SettingsSection, () => ReactNode> = {
  account: AccountSettings,
  general: GeneralSettings,
  appearance: AppearanceSettings,
  notifications: NotificationsSettings,
  voice: VoiceSettings,
  commands: CommandsSettings,
  ssh: SshSettings,
  phone: PhoneRemoteSettings,
  conversations: ConversationsSettings,
  sharePages: SharePagesSettings,
  components: ComponentsSettings,
  plugins: PluginSettings,
  grants: GrantSettings,
  backup: BackupSettings,
  developer: DeveloperSettings,
  about: AboutSettings,
};

/** A small colored tile per section; the account's is the person's own picture. */
function SectionTile({ id }: { id: SettingsSection }) {
  const { data: status } = useAuthStatus();
  if (id === 'account') {
    return <UserAvatar user={status?.user} size={22} className={styles.avatarTile} />;
  }
  return (
    <span className={styles.tile} data-hue={ICONS[id].hue} aria-hidden="true">
      {ICONS[id].icon}
    </span>
  );
}

export function SettingsPage() {
  const { t } = useTranslation();
  const params = useParams({ strict: false });
  const section: SettingsSection = isSettingsSection(params.section) ? params.section : 'general';
  const Content = CONTENT[section];
  const frame = useRef<HTMLDivElement>(null);
  const nav = useRef<HTMLElement>(null);
  const selection = useRef<HTMLSpanElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const shown = useRef(section);
  // The section just left fades out over the one arriving, then goes.
  const [current, setCurrent] = useState(section);
  const [leaving, setLeaving] = useState<SettingsSection | null>(null);
  if (current !== section) {
    setCurrent(section);
    setLeaving(canAnimate(frame.current) && motionDuration('micro') > 0 ? current : null);
  }
  const Leaving = leaving && leaving !== section ? CONTENT[leaving] : null;
  // The store isn't open to this member: the two sections that lead there say so.
  const isStoreClosed = useIsStoreClosed();
  // Plugins have a section only while one of them brings settings, or while it is open.
  const hasPluginSettings = useSettingsPluginPages().length > 0;
  // Nor is there a record before a plugin ever asked to let someone operate this computer.
  const hasGrants = useHasGrants();
  // Developers have theirs, and so has whoever still has developer mode on; while the store is
  // open, everyone else applies there to become one.
  const isStoreOpen = useStoreStatus().open;
  const hasDeveloper = offersDevMode(useDevStatus().data) || isStoreOpen;
  // Voice input and the notification window are this computer's own, so a window linked to
  // another one leaves them out.
  const isLinked = useLinkedWindow() !== null;
  const sections = SETTINGS_SECTIONS.filter(
    (id) =>
      !(isLinked && (id === 'voice' || id === 'notifications')) &&
      (id !== 'plugins' || hasPluginSettings || isStoreClosed || section === 'plugins') &&
      (id !== 'grants' || hasGrants || section === 'grants') &&
      (id !== 'developer' || hasDeveloper || isStoreClosed || section === 'developer'),
  );

  useEffect(() => {
    if (!leaving) return;
    const timer = setTimeout(() => setLeaving(null), motionDuration('micro') + 40);
    return () => clearTimeout(timer);
  }, [leaving]);

  // Arriving here focuses the page title, as every page does; this page manages it itself.
  useEffect(() => {
    const frameId = requestAnimationFrame(() =>
      frame.current
        ?.closest('#main')
        ?.querySelector<HTMLElement>('h1[data-page-title]')
        ?.focus({ preventScroll: true }),
    );
    return () => cancelAnimationFrame(frameId);
  }, []);

  // Another section is announced: focus moves to its title. Each section's address keeps its own
  // scroll position (PageLayout).
  useLayoutEffect(() => {
    if (shown.current === section) return;
    shown.current = section;
    heading.current?.focus({ preventScroll: true });
  }, [section]);

  // The selection glides to the current section; it is simply there the first time. It is
  // measured after every render: another section may appear above it, or go.
  useLayoutEffect(() => {
    const marker = selection.current;
    const link = nav.current?.querySelector<HTMLElement>(`[data-section="${section}"]`);
    if (!marker || !link || !nav.current) return;
    const top = link.getBoundingClientRect().top - nav.current.getBoundingClientRect().top;
    marker.style.setProperty('--selection-y', `${top}px`);
    if (!marker.hasAttribute('data-ready')) {
      marker.getBoundingClientRect();
      marker.setAttribute('data-ready', '');
    }
  });

  return (
    <PageLayout header={<PageHeader title={t('settings.title')} />} className={styles.page}>
      <div ref={frame} className={styles.frame}>
        <nav ref={nav} className={styles.nav} aria-label={t('settings.nav')}>
          <span ref={selection} className={styles.selection} aria-hidden="true" />
          <ul className={styles.links}>
            {sections.map((id) => (
              <li key={id}>
                <Link
                  href={`/settings/${id}`}
                  className={styles.link}
                  data-section={id}
                  aria-current={id === section ? 'page' : undefined}
                >
                  <SectionTile id={id} />
                  <span className={styles.label}>{t(`settings.sections.${id}`)}</span>
                </Link>
              </li>
            ))}
          </ul>
        </nav>
        <section
          className={styles.content}
          aria-labelledby="settings-section-title"
          data-focus-managed
        >
          <h2
            key={section}
            ref={heading}
            id="settings-section-title"
            className={styles.sectionTitle}
            tabIndex={-1}
          >
            {t(`settings.sections.${section}`)}
          </h2>
          <div className={styles.panes}>
            {Leaving && leaving && (
              <div key={leaving} className={styles.pane} data-leaving inert>
                <Leaving />
              </div>
            )}
            <div key={section} className={styles.pane}>
              <Content />
            </div>
          </div>
        </section>
      </div>
    </PageLayout>
  );
}
