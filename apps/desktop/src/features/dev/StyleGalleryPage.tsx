import { Ellipsis, FolderPlus, Play, Plus, Sparkle, Square, Trash } from 'lucide-react';
import { useState } from 'react';
import { DialogTrigger, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { SHORTCUTS } from '@/app/shortcuts';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { COLORS } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Avatar } from '@/ui/Avatar';
import { Banner } from '@/ui/Banner';
import { Button } from '@/ui/Button';
import { Card } from '@/ui/Card';
import { Checkbox } from '@/ui/Checkbox';
import { Chip, ToggleChip } from '@/ui/Chip';
import { EmptyState } from '@/ui/EmptyState';
import { IconButton } from '@/ui/IconButton';
import { InlineError } from '@/ui/InlineError';
import { Menu, MenuItem, MenuSection, MenuSeparator } from '@/ui/Menu';
import { NumberField } from '@/ui/NumberField';
import { PageHeader } from '@/ui/PageHeader';
import { PageLayout } from '@/ui/PageLayout';
import { ProgressBar } from '@/ui/ProgressBar';
import { SecureField } from '@/ui/SecureField';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { StatusDot } from '@/ui/StatusDot';
import { Switch } from '@/ui/Switch';
import { TextField } from '@/ui/TextField';
import { showToast } from '@/ui/Toast';
import { MockScenarios } from './MockScenarios';
import styles from './StyleGalleryPage.module.css';

const SWATCHES = [
  '--color-window',
  '--color-sidebar',
  '--color-fill',
  '--color-surface',
  '--color-surface-raised',
  '--color-control',
  '--color-text',
  '--color-text-secondary',
  '--color-text-tertiary',
  '--color-accent',
  '--color-ok-dot',
  '--color-warn-dot',
  '--color-danger-dot',
  '--color-off-dot',
];

const TYPE_SCALE = [
  ['hero', '--text-hero'],
  ['title', '--text-title'],
  ['subheading', '--text-subheading'],
  ['body', '--text-body'],
  ['secondary', '--text-secondary'],
  ['caption', '--text-caption'],
] as const;

/** Development page: tokens and every primitive in its states, plus mock controls. */
export function StyleGalleryPage() {
  const { t } = useTranslation();
  const sampleError = describeError(
    {
      code: 'proxy_timeout',
      message: 'the proxy did not answer in time',
      params: { proxy: 'Singapore' },
    },
    currentLanguage(),
  );
  const [segment, setSegment] = useState<'system' | 'light' | 'dark'>('system');
  const [proxy, setProxy] = useState<string | null>('tokyo');
  const [enabled, setEnabled] = useState(true);
  const [checked, setChecked] = useState(true);
  const [sheetOpen, setSheetOpen] = useState(false);

  return (
    <PageLayout header={<PageHeader title={t('dev.title')} />}>
      <MockScenarios />

      <section className={styles.section}>
        <h2 className={styles.heading}>{t('dev.colors')}</h2>
        <div className={styles.swatches}>
          {SWATCHES.map((token) => (
            <div key={token} className={styles.swatch}>
              <span style={{ background: `var(${token})` }} />
              <code>{token.replace('--color-', '')}</code>
            </div>
          ))}
          {COLORS.map((color) => (
            <div key={color} className={styles.swatch}>
              <Avatar name={t(`colors.${color}`)} color={color} size="large" />
              <code>{color}</code>
            </div>
          ))}
        </div>
      </section>

      <section className={styles.section}>
        <h2 className={styles.heading}>{t('dev.type')}</h2>
        <Card className={styles.stack}>
          {TYPE_SCALE.map(([name, token]) => (
            <p key={name} style={{ fontSize: `var(${token})` }}>
              <code className={styles.token}>{name}</code> {t('overview.emptyDescription')}
            </p>
          ))}
        </Card>
      </section>

      <section className={styles.section}>
        <h2 className={styles.heading}>{t('dev.controls')}</h2>
        <Card className={styles.stack}>
          <div className={styles.row}>
            <Button variant="primary" icon={<Plus />}>
              {t('overview.addAccount')}
            </Button>
            <Button icon={<Play />}>{t('common.start')}</Button>
            <Button icon={<Square />} isPending>
              {t('common.stop')}
            </Button>
            <Button variant="plain">{t('common.cancel')}</Button>
            <Button variant="destructive" icon={<Trash />}>
              {t('common.delete')}
            </Button>
            <Button isDisabled>{t('common.save')}</Button>
            <Button size="small">{t('common.retry')}</Button>
            <Button size="large" variant="primary">
              {t('common.continue')}
            </Button>
            <IconButton label={t('common.more')} icon={<Ellipsis />} />
            <IconButton
              label={t('workspace.shareFolder')}
              icon={<FolderPlus />}
              variant="secondary"
            />
          </div>
          <div className={styles.row}>
            <SegmentedControl
              aria-label={t('dev.controls')}
              value={segment}
              onChange={setSegment}
              segments={[
                { id: 'system', label: t('settings.appearance.themeSystem') },
                { id: 'light', label: t('settings.appearance.themeLight') },
                { id: 'dark', label: t('settings.appearance.themeDark') },
              ]}
            />
            <Switch isSelected={enabled} onChange={setEnabled}>
              {t('dev.sample')}
            </Switch>
            <Checkbox isSelected={checked} onChange={setChecked}>
              {t('quit.dontAskAgain')}
            </Checkbox>
          </div>
          <div className={styles.row}>
            <Chip variant="command">claude1</Chip>
            <Chip variant="ok">{t('status.running')}</Chip>
            <Chip variant="warn">{t('status.starting')}</Chip>
            <Chip variant="danger">{t('status.failed')}</Chip>
            <ToggleChip leading={<Avatar name="Work" color="blue" />} defaultSelected>
              Work
            </ToggleChip>
            <ToggleChip leading={<Avatar name="Research" color="green" />}>Research</ToggleChip>
            <StatusDot tone="ok" />
            <StatusDot tone="warn" />
            <StatusDot tone="danger" />
            <StatusDot tone="off" />
            <Spinner />
          </div>
        </Card>
        <Card material="opaque" className={styles.form}>
          <TextField
            label={t('accountForm.name')}
            placeholder={t('accountForm.namePlaceholder')}
            description={t('dev.sample')}
          />
          <TextField
            label={t('proxies.editor.host')}
            isMono
            defaultValue="tokyo1.example"
            errorMessage={t('proxies.editor.errors.host')}
          />
          <SecureField label={t('proxies.editor.password')} defaultValue="demo-password" />
          <NumberField
            label={t('accountForm.disk')}
            defaultValue={64}
            minValue={16}
            formatOptions={{ style: 'unit', unit: 'gigabyte' }}
          />
          <Select label={t('accountForm.proxy')} value={proxy} onChange={setProxy}>
            <SelectItem id="tokyo" detail="203.0.113.7">
              Tokyo 1
            </SelectItem>
            <SelectItem id="osaka" detail="198.51.100.24">
              Osaka Home
            </SelectItem>
          </Select>
          <ProgressBar
            label={t('settings.components.downloading', { done: '412 MB', total: '1.1 GB' })}
            detail={t('time.eta', { minutes: 2 })}
            value={37}
          />
          <ProgressBar label={t('settings.components.resolving')} isIndeterminate />
        </Card>
      </section>

      <section className={styles.section}>
        <h2 className={styles.heading}>{t('dev.feedback')}</h2>
        <Banner tone="progress">{t('banner.reconnecting')}</Banner>
        <Banner
          tone="warn"
          onDismiss={() => {}}
          actions={<Button size="small">{t('common.showLogs')}</Button>}
        >
          {t('banner.crashed')}
        </Banner>
        <Banner tone="info" onDismiss={() => {}}>
          {t('banner.updated')}
        </Banner>
        <InlineError
          title={sampleError.title}
          hint={sampleError.hint}
          details={{ code: 'proxy_timeout', message: 'the proxy did not answer in time' }}
          actions={
            <>
              <Button size="small" variant="primary">
                {t('errorAction.startAgain')}
              </Button>
              <Button size="small">{t('errorAction.checkProxy')}</Button>
            </>
          }
        />
        <Card>
          <EmptyState
            icon={<Sparkle />}
            title={t('overview.emptyTitle')}
            description={t('overview.emptyDescription')}
            actions={<Button variant="primary">{t('overview.addAccount')}</Button>}
            footnote={t('dev.sample')}
          />
        </Card>
      </section>

      <section className={styles.section}>
        <h2 className={styles.heading}>{t('dev.overlays')}</h2>
        <div className={styles.row}>
          <MenuTrigger>
            <Button icon={<Ellipsis />}>{t('common.more')}</Button>
            <Menu>
              <MenuSection>
                <MenuItem icon={<Play />} shortcut={SHORTCUTS.start.display}>
                  {t('common.start')}
                </MenuItem>
                <MenuItem icon={<Square />} shortcut={SHORTCUTS.stop.display}>
                  {t('common.stop')}
                </MenuItem>
              </MenuSection>
              <MenuSeparator />
              <MenuSection title={t('nav.folders')}>
                <MenuItem icon={<FolderPlus />} detail="~/Developer/app">
                  app
                </MenuItem>
              </MenuSection>
              <MenuSeparator />
              <MenuItem icon={<Trash />} isDestructive>
                {t('account.delete')}
              </MenuItem>
            </Menu>
          </MenuTrigger>
          <Button onPress={() => setSheetOpen(true)}>{t('nav.addAccount')}</Button>
          <Sheet
            isOpen={sheetOpen}
            onOpenChange={setSheetOpen}
            title={t('nav.addAccount')}
            description={t('overview.emptyDescription')}
            footer={(close) => (
              <>
                <Button onPress={close}>{t('common.cancel')}</Button>
                <Button variant="primary" onPress={close}>
                  {t('common.save')}
                </Button>
              </>
            )}
          >
            <div className={styles.form}>
              <TextField
                label={t('accountForm.name')}
                placeholder={t('accountForm.namePlaceholder')}
                autoFocus
              />
            </div>
          </Sheet>
          <DialogTrigger>
            <Button variant="destructive">{t('common.delete')}</Button>
            <AlertDialog
              tone="danger"
              icon={<Trash />}
              title={t('deleteAccount.title', { name: 'Work' })}
              actions={(close) => (
                <>
                  <Button onPress={close} autoFocus>
                    {t('common.cancel')}
                  </Button>
                  <Button variant="destructive" onPress={close}>
                    {t('common.delete')}
                  </Button>
                </>
              )}
            >
              <p>{t('overview.emptyDescription')}</p>
            </AlertDialog>
          </DialogTrigger>
          <Button
            onPress={() =>
              showToast({
                title: t('dev.toastSample'),
                description: t('dev.toastSampleDescription'),
                tone: 'success',
              })
            }
          >
            {t('dev.showToast')}
          </Button>
        </div>
        <SettingsGroup title={t('nav.settings')} description={t('dev.sample')}>
          <SettingsRow label={t('dev.sample')} description={t('overview.emptyDescription')}>
            <Switch aria-label={t('dev.sample')} isSelected={enabled} onChange={setEnabled} />
          </SettingsRow>
          <SettingsRow label={t('dev.sample')}>
            <Button size="small">{t('common.edit')}</Button>
          </SettingsRow>
        </SettingsGroup>
      </section>
    </PageLayout>
  );
}
