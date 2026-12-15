import { ChevronDown } from 'lucide-react';
import { useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Chip } from '@/ui/Chip';
import { NotesText } from '../parts/NotesText';
import { useStoreFormat } from '../parts/useStoreFormat';
import type { StorePluginPage, StoreVersion } from '../types';
import { Block, Pane } from './Block';
import styles from './VersionPane.module.css';

const SHOWN = 3;

function versionsOf(page: StorePluginPage): StoreVersion[] {
  if (page.versions.length > 0) return page.versions;
  const { version, build, minApp, size, publishedAt } = page;
  return [{ version, build, minApp, size, publishedAt, notes: null }];
}

/**
 * 版本紀錄: the newest few, each with when it came out, its size, the app it needs and what
 * changed, in its publisher's words.
 */
export function VersionPane({ page }: { page: StorePluginPage }) {
  const { t } = useTranslation();
  const format = useStoreFormat();
  const [isAll, setIsAll] = useState(false);
  const versions = versionsOf(page);
  const shown = isAll ? versions : versions.slice(0, SHOWN);
  return (
    <Block title={t('store.page.versions')}>
      <Pane>
        <ol className={styles.versions}>
          {shown.map((version, index) => (
            <li key={`${version.version}:${version.build}`} className={styles.version}>
              <div className={styles.head}>
                <span className={styles.number}>{version.version}</span>
                {index === 0 && (
                  <Chip variant="info" className={styles.latest}>
                    {t('store.page.latest')}
                  </Chip>
                )}
                <time className={styles.date} dateTime={version.publishedAt}>
                  {format.day(version.publishedAt)}
                </time>
              </div>
              {version.notes?.trim() && (
                <NotesText text={version.notes.trim()} lines={3} className={styles.notes} />
              )}
              <p className={styles.detail}>
                {t('store.page.versionDetail', {
                  size: format.bytes(version.size),
                  version: version.minApp,
                })}
              </p>
            </li>
          ))}
        </ol>
        {versions.length > SHOWN && !isAll && (
          <Button className={styles.all} onPress={() => setIsAll(true)}>
            {t('store.page.allVersions', { count: versions.length })}
            <ChevronDown aria-hidden="true" />
          </Button>
        )}
      </Pane>
    </Block>
  );
}
