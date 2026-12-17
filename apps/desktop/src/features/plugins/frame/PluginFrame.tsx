import {
  CircleAlert,
  CircleArrowUp,
  CirclePause,
  PackageX,
  PowerOff,
  ShieldBan,
  Unplug,
} from 'lucide-react';
import { type CSSProperties, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { InstalledPlugin, PluginPlace, PluginPlacement } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { Spinner } from '@/ui/Spinner';
import { onAppearanceChange, pluginAppearance } from './appearance';
import { type Availability, availabilityOf, pageVersion } from './availability';
import { FrameBridge } from './bridge';
import { usePluginFrameEnvironment } from './environment';
import { registerFrame } from './frameRegistry';
import styles from './PluginFrame.module.css';
import { PluginNotice as Notice } from './PluginNotice';
import { CONNECT_TIMEOUT, HEIGHTS, type PluginAppearance, SIZED_PLACES } from './protocol';

/** How long the page itself may take to arrive before it counts as failed. */
const LOAD_TIMEOUT = 20_000;

/** The frame's sandbox: scripts in an opaque origin, nothing else. */
export const FRAME_SANDBOX = 'allow-scripts';

type Phase = 'address' | 'loading' | 'shown' | 'timeout' | 'failed' | 'left' | 'newerApp';

export interface PluginFrameProps {
  /** Undefined while the list loads; null once it is known not to be installed. */
  plugin: InstalledPlugin | null | undefined;
  placement: PluginPlacement;
  /** Where it shows, when not where the manifest placed it (a page opened in a window). */
  where?: PluginPlace;
  density?: 'page' | 'compact';
  /** The page has connected and is on screen. */
  onShown?: () => void;
  className?: string;
}

/**
 * A plugin's page in a sandboxed frame, connected to its own plugin and nothing else. Until it
 * connects, and whenever it can't show, the app explains in its place.
 */
export function PluginFrame({
  plugin,
  placement,
  where = placement.place,
  density = 'page',
  onShown,
  className,
}: PluginFrameProps) {
  const { t } = useTranslation();
  const environment = usePluginFrameEnvironment();
  const availability: Availability | 'listing' =
    plugin === undefined ? 'listing' : availabilityOf(plugin);
  const isReady = availability === 'ready';
  const [attempt, setAttempt] = useState(0);
  const loadKey = plugin
    ? [plugin.id, placement.id, placement.entry, pageVersion(plugin), attempt].join('\n')
    : null;
  const [address, setAddress] = useState<{ key: string; url: string } | null>(null);
  const [phase, setPhase] = useState<Phase>('address');
  const [height, setHeight] = useState<number | null>(null);
  const frame = useRef<HTMLIFrameElement>(null);
  const isRunning = useRef(isReady);
  isRunning.current = isReady;

  // Each load asks the shell for a fresh address: its ticket lets exactly one load through.
  // biome-ignore lint/correctness/useExhaustiveDependencies: loadKey names the plugin, page and version to load
  useEffect(() => {
    if (!isReady || !plugin || loadKey === null) {
      // A ticket lets one load through: the address used before is spent.
      setAddress(null);
      return;
    }
    let isCurrent = true;
    setPhase('address');
    environment.frameUrl(plugin.slug, placement.entry).then(
      (url) => {
        if (!isCurrent) return;
        setAddress({ key: loadKey, url });
        setPhase('loading');
      },
      () => {
        if (isCurrent) setPhase('failed');
      },
    );
    return () => {
      isCurrent = false;
    };
  }, [isReady, loadKey, environment]);

  const url = address && address.key === loadKey ? address.url : null;
  // The page shows only while it may: when the plugin stops, or the page leaves, the frame goes
  // and its port closes with it.
  const liveUrl = isReady && (phase === 'loading' || phase === 'shown') ? url : null;

  // The bridge lives as long as this one load of the page.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new address is a new page to connect
  useEffect(() => {
    const element = frame.current;
    if (!liveUrl || !plugin || !element) return;
    let appearance: PluginAppearance | null = null;
    let pendingHeight: number | null = null;
    let heightFrame = 0;
    let loads = 0;
    const timers: ReturnType<typeof setTimeout>[] = [];
    const bridge = new FrameBridge({
      page: placement.id,
      where,
      appearance: () => {
        appearance ??= pluginAppearance();
        return appearance;
      },
      call: (json) => environment.call(plugin.id, placement.id, json),
      isRunning: () => isRunning.current,
      onConnect: () => setPhase('shown'),
      onNeedsNewerApp: () => {
        bridge.close();
        setPhase('newerApp');
      },
      onHeight: (px) => {
        pendingHeight = px;
        heightFrame ||= requestAnimationFrame(() => {
          heightFrame = 0;
          setHeight(pendingHeight);
        });
      },
    });
    const unregister = registerFrame({
      window: () => element.contentWindow,
      connect: (source, version) => bridge.connect(source, version),
    });
    const stopMessages = environment.onMessage(plugin.id, placement.id, (json) =>
      bridge.deliver(json),
    );
    const stopAppearance = onAppearanceChange(() => {
      appearance = null;
      bridge.appearanceChanged();
    });
    // The app loads the page once; a second load means the page went somewhere else.
    const onLoad = () => {
      loads += 1;
      if (loads === 1) {
        timers.push(
          setTimeout(() => {
            if (!bridge.isConnected)
              setPhase((current) => (current === 'loading' ? 'timeout' : current));
          }, CONNECT_TIMEOUT),
        );
      } else {
        bridge.close();
        setPhase('left');
      }
    };
    element.addEventListener('load', onLoad);
    timers.push(
      setTimeout(() => {
        if (loads === 0) setPhase((current) => (current === 'loading' ? 'failed' : current));
      }, LOAD_TIMEOUT),
    );
    return () => {
      element.removeEventListener('load', onLoad);
      for (const timer of timers) clearTimeout(timer);
      cancelAnimationFrame(heightFrame);
      stopAppearance();
      stopMessages();
      unregister();
      bridge.close();
    };
  }, [liveUrl]);

  const reload = () => {
    setHeight(null);
    setAttempt((count) => count + 1);
  };
  const reloadButton = (
    <Button size="small" onPress={reload}>
      {t('pluginFrames.reload')}
    </Button>
  );
  const isShown = liveUrl !== null && phase === 'shown';
  useEffect(() => {
    if (isShown) onShown?.();
  }, [isShown, onShown]);
  const limits = SIZED_PLACES.has(where) ? HEIGHTS[where] : undefined;
  // Settings and the toolbar keep the page's height from the start, so nothing jumps as it comes.
  const isSized =
    limits !== undefined &&
    (isReady
      ? phase === 'address' || phase === 'loading' || phase === 'shown'
      : availability === 'listing' || availability === 'starting');
  const style = isSized
    ? ({ '--plugin-frame-height': `${height ?? limits.initial}px` } as CSSProperties)
    : undefined;

  const notice = (() => {
    const props = { density } as const;
    switch (availability) {
      case 'listing':
      case 'starting':
        return <Loading label={t('pluginFrames.loading')} />;
      case 'missing':
        return (
          <Notice
            {...props}
            icon={<PackageX />}
            title={t('pluginFrames.missing.title')}
            description={t('pluginFrames.missing.body')}
          />
        );
      case 'disabled':
        return (
          <Notice
            {...props}
            icon={<PowerOff />}
            title={t('pluginFrames.disabled.title')}
            description={t('pluginFrames.disabled.body')}
          />
        );
      case 'blocked':
        return (
          <Notice
            {...props}
            icon={<ShieldBan />}
            title={t('pluginFrames.blocked.title')}
            description={t('pluginFrames.blocked.body')}
            quote={
              plugin?.blocked?.reason
                ? { label: t('pluginFrames.blocked.reason'), text: plugin.blocked.reason }
                : undefined
            }
          />
        );
      case 'stopped':
        return <Notice {...props} icon={<CirclePause />} title={t('pluginFrames.stopped')} />;
      case 'failed':
        return (
          <Notice
            {...props}
            icon={<CircleAlert />}
            title={t('pluginFrames.crashed.title')}
            description={t('pluginFrames.crashed.body')}
          />
        );
      default:
        break;
    }
    switch (phase) {
      case 'address':
      case 'loading':
        return <Loading label={t('pluginFrames.loading')} />;
      case 'timeout':
        return (
          <Notice
            {...props}
            icon={<Unplug />}
            title={t('pluginFrames.timeout.title')}
            description={t('pluginFrames.timeout.body')}
            action={reloadButton}
          />
        );
      case 'left':
        return (
          <Notice
            {...props}
            icon={<CircleAlert />}
            title={t('pluginFrames.left.title')}
            description={t('pluginFrames.left.body')}
            action={reloadButton}
          />
        );
      case 'newerApp':
        return (
          <Notice
            {...props}
            icon={<CircleArrowUp />}
            title={t('pluginFrames.newerApp.title')}
            description={t('pluginFrames.newerApp.body')}
          />
        );
      case 'failed':
        return (
          <Notice
            {...props}
            icon={<CircleAlert />}
            title={t('pluginFrames.loadFailed')}
            action={reloadButton}
          />
        );
      default:
        return null;
    }
  })();

  return (
    <div
      className={classNames(styles.frame, className)}
      data-fill={limits ? undefined : ''}
      data-sized={isSized ? '' : undefined}
      data-shown={isShown || undefined}
      style={style}
    >
      {liveUrl && (
        <iframe
          key={liveUrl}
          ref={frame}
          className={styles.iframe}
          src={liveUrl}
          title={
            plugin
              ? t('pluginFrames.frameTitle', { plugin: plugin.name, page: placement.title })
              : ''
          }
          sandbox={FRAME_SANDBOX}
          allow=""
          referrerPolicy="no-referrer"
          inert={!isShown}
        />
      )}
      {notice && <div className={styles.cover}>{notice}</div>}
    </div>
  );
}

function Loading({ label }: { label: string }) {
  return (
    <div className={styles.loading} role="status">
      <Spinner size="small" />
      <span>{label}</span>
    </div>
  );
}
