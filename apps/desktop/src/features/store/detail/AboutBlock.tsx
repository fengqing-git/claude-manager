import '@/features/claudeChat/chatTheme.css';
import { ChevronDown, Info } from 'lucide-react';
import { type CSSProperties, useCallback, useLayoutEffect, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Markdown } from '@/features/claudeChat/Markdown';
import { useHost } from '@/ipc/DaemonProvider';
import { isSecureLink } from '../parts/secureLink';
import type { StorePluginPage } from '../types';
import styles from './AboutBlock.module.css';
import { Block } from './Block';

/** About as tall as eight lines of the description; a longer one opens with 「更多」. */
const CLAMP_PX = 172;

/**
 * 介紹: the developer's description. It is someone else's Markdown, read by the app's own
 * small reader: nothing in it runs as HTML, pictures stay words, and only https addresses
 * become links, which open in the browser.
 */
export function AboutBlock({ page }: { page: StorePluginPage }) {
  const { t } = useTranslation();
  const host = useHost();
  const body = useRef<HTMLDivElement>(null);
  const [isLong, setIsLong] = useState(false);
  const [isOpen, setIsOpen] = useState(false);
  const text = page.description?.trim() ?? '';
  const openLink = useCallback(
    (url: string) => {
      if (isSecureLink(url)) void host.openExternal(url);
    },
    [host],
  );

  // biome-ignore lint/correctness/useExhaustiveDependencies: measure again for new text.
  useLayoutEffect(() => {
    const element = body.current;
    if (!element) return;
    const measure = () => setIsLong(element.scrollHeight > CLAMP_PX + 24);
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [text]);

  const isClamped = isLong && !isOpen;
  return (
    <Block title={t('store.page.about')}>
      <div className={styles.about}>
        <div
          ref={body}
          className={styles.description}
          data-clamped={isClamped || undefined}
          style={{ '--_clamp': `${CLAMP_PX}px` } as CSSProperties}
        >
          <Markdown text={text} onLink={openLink} isSecureOnly />
        </div>
        {isClamped && (
          <Button className={styles.more} onPress={() => setIsOpen(true)}>
            {t('store.page.more')}
            <ChevronDown aria-hidden="true" />
          </Button>
        )}
        <p className={styles.requirement}>
          <Info aria-hidden="true" />
          {t('store.page.requires', { version: page.minApp })}
        </p>
      </div>
    </Block>
  );
}
