import { Folder as FolderIcon, FolderX, Info, X } from 'lucide-react';
import { type MouseEvent, useEffect, useId, useMemo, useRef, useState } from 'react';
import { Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { languageTag } from '@/i18n';
import { shortcutLabel } from '@/lib/platform';
import { Banner } from '@/ui/Banner';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { IconButton } from '@/ui/IconButton';
import { announce, LiveRegion } from '@/ui/LiveRegion';
import { Spinner } from '@/ui/Spinner';
import type { PickerMessage } from '../protocol';
import { FolderList } from './FolderList';
import styles from './FolderPicker.module.css';
import { footerNote, footerProblem } from './footerText';
import { NewFolderRow } from './NewFolderRow';
import { PickerFooter } from './PickerFooter';
import { PickerSidebar } from './PickerSidebar';
import { PickerToolbar } from './PickerToolbar';
import { type ErrorContext, pickerErrorText } from './pickerErrors';
import { crumbsFor, hostFolderLabel, shownFolders } from './pickerNames';
import { folderName } from './pickerPaths';
import {
  answerFor,
  chosenFolders,
  type Folder,
  isTooMany,
  needsSharing,
  parentLocation,
  visibleFolders,
} from './pickerState';
import type { PickerHost } from './pickerWire';
import { usePicker } from './usePicker';
import { usePickerKeys } from './usePickerKeys';

export interface FolderPickerProps {
  message: PickerMessage;
  host: PickerHost;
  /** False while the sheet leaves. */
  isOpen: boolean;
  /** The picker answered or was left; the sheet should go. */
  onDone(): void;
  /** The sheet has left the screen. */
  onGone(): void;
}

/**
 * Claude Desktop's folder chooser, answered here: a sheet that drops from the top of the
 * window over Claude's dimmed pixels, with this computer's places, the account's shared
 * folders and Linux's own.
 */
export function FolderPicker({ message, host, isOpen, onDone, onGone }: FolderPickerProps) {
  const { t } = useTranslation();
  const picker = usePicker(host, message.request, onDone);
  const { places, placesError, state, busy, problem } = picker;
  const { location, listing } = state;
  const { platform, language, multiple } = message;
  const [isCreating, setIsCreating] = useState(false);
  const [dialog, setDialog] = useState<HTMLElement | null>(null);
  const gridRef = useRef<HTMLDivElement>(null);
  const descriptionId = useId();
  const subtitleId = useId();
  const noteId = useId();

  const crumbs = useMemo(
    () => (places && location ? crumbsFor(location, places, platform, t) : []),
    [places, location, platform, t],
  );
  const currentName = crumbs.at(-1)?.label ?? '';
  const isLinux = location?.section === 'linux';
  const section = location?.section ?? 'computer';
  const locale = languageTag(language);
  const folders = useMemo(
    () =>
      listing && places
        ? shownFolders(
            visibleFolders(listing, state.showHidden),
            section,
            places,
            platform,
            locale,
            t,
          )
        : [],
    [listing, places, state.showHidden, section, platform, locale, t],
  );
  const hiddenCount = listing ? listing.folders.length - visibleFolders(listing, false).length : 0;
  const chosen = places
    ? shownFolders(chosenFolders(state, currentName), section, places, platform, locale, t)
    : [];
  const isReady = state.status === 'ready' && listing !== null;

  const shares = location !== null && needsSharing(location, chosen);
  const isOverLimit = isTooMany(chosen);
  const parent = location ? parentLocation(location, listing) : null;

  const nameOf = (path: string) =>
    isLinux || !places ? folderName(path) : hostFolderLabel(path, places, platform, t);
  const errorContext: ErrorContext = {
    language,
    account: places?.account ?? '',
    nameOf,
  };

  const note =
    isReady && places && location
      ? footerNote({ location, places, chosen, shares, isOverLimit }, t)
      : null;
  const acceptText = shares
    ? t('desktopPicker.footer.shareAndChoose')
    : (language === 'en' && message.acceptLabel) || t('desktopPicker.footer.choose');

  const accept = () => {
    if (!location || !isReady || isOverLimit || busy) return;
    picker.accept(answerFor(location, chosen));
  };

  const open = (folder: Folder) => {
    if (!location) return;
    setIsCreating(false);
    picker.go({ ...location, path: folder.path });
  };

  const goTo = (path: string) => {
    if (!location) return;
    setIsCreating(false);
    picker.go({ ...location, path });
  };

  // Spoken: where the picker is once listed, what went wrong, and that the choice will share.
  const listedAnnouncement =
    state.status === 'ready'
      ? t('desktopPicker.list.loaded', { count: folders.length, folder: currentName })
      : null;
  useEffect(() => {
    if (listedAnnouncement) announce(listedAnnouncement);
  }, [listedAnnouncement]);
  const failure =
    state.status === 'failed' && state.error
      ? pickerErrorText(state.error, { ...errorContext, folder: location?.path }, t)
      : null;
  const failureTitle = failure?.title ?? null;
  useEffect(() => {
    if (failureTitle) announce(failureTitle);
  }, [failureTitle]);
  const shareText = note?.tone === 'share' ? note.text : null;
  useEffect(() => {
    if (shareText) announce(shareText);
  }, [shareText]);

  // Once the name field goes, the focus goes back to what made it, or to the new folder,
  // selected in the list as soon as the list has it.
  const focusAfterCreating = useRef<'button' | 'list' | null>(null);
  useEffect(() => {
    const target = focusAfterCreating.current;
    if (isCreating || !target || !dialog) return;
    if (target === 'list' && !isReady) return;
    focusAfterCreating.current = null;
    const element =
      target === 'list' ? gridRef.current : dialog.querySelector<HTMLElement>('[data-new-folder]');
    element?.focus();
  }, [isCreating, isReady, dialog]);

  const isMac = platform === 'macos';
  usePickerKeys(dialog, {
    isMac,
    grid: gridRef,
    onUp: picker.up,
    onAccept: accept,
    onOpenSelected: () => {
      const only = state.selected.length === 1 ? state.selected[0] : undefined;
      const folder = folders.find((candidate) => candidate.path === only);
      if (folder) open(folder);
    },
  });

  // A click on the list's empty part chooses the folder shown again.
  const onListClick = (event: MouseEvent) => {
    if (!(event.target instanceof Element) || event.target.closest('[role="row"]')) return;
    if (state.selected.length > 0) picker.select([]);
  };

  const title = t(multiple ? 'desktopPicker.titleMultiple' : 'desktopPicker.title');
  const canMakeFolder = !isLinux && location !== null;

  return (
    <ModalOverlay
      isOpen={isOpen}
      onOpenChange={(next) => {
        if (!next) picker.cancel();
      }}
      isDismissable={busy === null && !isCreating}
      isKeyboardDismissDisabled={busy === 'accept'}
      // Only the dimmed backdrop itself closes the sheet. WebKit aims a click whose press and
      // release landed on different rows (a double click that opened a folder) at <html>,
      // which would otherwise count as a click outside.
      shouldCloseOnInteractOutside={(element) => isBackdrop(element)}
      className={styles.overlay}
    >
      <Modal className={styles.sheet}>
        <Dialog
          ref={setDialog}
          className={styles.dialog}
          aria-describedby={message.title ? `${descriptionId} ${subtitleId}` : descriptionId}
        >
          <Gone onGone={onGone} />
          <header className={styles.header} data-tauri-drag-region>
            <span className={styles.mark} aria-hidden="true">
              <FolderIcon />
            </span>
            <div className={styles.titles} data-tauri-drag-region>
              <Heading slot="title" className={styles.title} data-tauri-drag-region>
                {title}
              </Heading>
              {message.title && (
                <p id={subtitleId} className={styles.subtitle} data-tauri-drag-region>
                  {message.title}
                </p>
              )}
              <p id={descriptionId} className="visually-hidden">
                {t(multiple ? 'desktopPicker.descriptionMultiple' : 'desktopPicker.description')}
              </p>
            </div>
            <IconButton
              label={t('desktopPicker.close')}
              icon={<X />}
              size="small"
              className={styles.close}
              isDisabled={busy === 'accept'}
              onPress={picker.cancel}
            />
          </header>
          {/* Nothing changes under an answer on its way. */}
          <div className={styles.body} inert={busy === 'accept' || undefined}>
            {places ? (
              <PickerSidebar
                places={places}
                platform={platform}
                location={location}
                isBrowsing={busy === 'browse'}
                onGo={(next) => {
                  setIsCreating(false);
                  picker.go(next);
                }}
                onBrowse={picker.browse}
              />
            ) : (
              <div className={styles.sidebarSpace} />
            )}
            <section className={styles.main} aria-label={currentName || title}>
              {places && location ? (
                <>
                  <PickerToolbar
                    crumbs={crumbs}
                    canGoUp={parent !== null}
                    upShortcut={shortcutLabel(isMac ? '⌘↑' : '⌥↑')}
                    showHidden={state.showHidden}
                    canMakeFolder={canMakeFolder}
                    isReady={isReady}
                    onUp={picker.up}
                    onCrumb={goTo}
                    onShowHidden={picker.setShowHidden}
                    onNewFolder={() => setIsCreating(true)}
                  />
                  {isCreating && canMakeFolder && isReady && (
                    <NewFolderRow
                      onCancel={() => {
                        setIsCreating(false);
                        focusAfterCreating.current = 'button';
                      }}
                      onCreate={async (name) => {
                        const error = await picker.makeFolder(name);
                        if (!error) {
                          setIsCreating(false);
                          focusAfterCreating.current = 'list';
                          announce(t('desktopPicker.newFolder.created', { name }));
                          return null;
                        }
                        return pickerErrorText(
                          error,
                          { ...errorContext, folder: listing?.path, name },
                          t,
                        ).title;
                      }}
                    />
                  )}
                  {failure && (
                    <Banner
                      tone="danger"
                      className={styles.listProblem}
                      actions={
                        <Button size="small" onPress={picker.retry}>
                          {t('desktopPicker.list.retry')}
                        </Button>
                      }
                    >
                      <span className={styles.problemTitle}>{failure.title}</span>
                      {failure.hint && <span className={styles.problemHint}>{failure.hint}</span>}
                    </Banner>
                  )}
                  {/* biome-ignore lint/a11y/noStaticElementInteractions: the rows take the keyboard; this only clears a pointer's selection */}
                  {/* biome-ignore lint/a11y/useKeyWithClickEvents: Escape and the rows do this for the keyboard */}
                  <div className={styles.scroller} onClick={onListClick}>
                    <FolderList
                      gridRef={gridRef}
                      folders={folders}
                      multiple={multiple}
                      selected={state.selected}
                      label={t('desktopPicker.list.label', { folder: currentName })}
                      isLoading={state.status === 'loading'}
                      emptyState={
                        failure ? null : (
                          <EmptyState
                            headingLevel={3}
                            icon={<FolderIcon />}
                            title={t('desktopPicker.list.emptyTitle')}
                            description={t(
                              isLinux
                                ? 'desktopPicker.list.emptyHintLinux'
                                : 'desktopPicker.list.emptyHint',
                              { folder: currentName },
                            )}
                          />
                        )
                      }
                      onSelect={picker.select}
                      onOpen={open}
                    />
                    {isReady && (listing.truncated || (hiddenCount > 0 && !state.showHidden)) && (
                      <div className={styles.listNotes}>
                        {listing.truncated && (
                          <p className={styles.listNote}>
                            <Info aria-hidden="true" />
                            {t('desktopPicker.list.truncated', { count: listing.folders.length })}
                          </p>
                        )}
                        {hiddenCount > 0 && !state.showHidden && (
                          <p className={styles.listNote}>
                            {t('desktopPicker.list.hiddenOnly', { count: hiddenCount })}
                            <Button
                              variant="plain"
                              size="small"
                              className={styles.inlineButton}
                              onPress={() => picker.setShowHidden(true)}
                            >
                              {t('desktopPicker.list.showHidden')}
                            </Button>
                          </p>
                        )}
                      </div>
                    )}
                  </div>
                </>
              ) : placesError ? (
                <div className={styles.center}>
                  <EmptyState
                    headingLevel={3}
                    icon={<FolderX />}
                    title={pickerErrorText(placesError, errorContext, t).title}
                    description={pickerErrorText(placesError, errorContext, t).hint}
                  />
                </div>
              ) : (
                <div className={styles.center}>
                  <Spinner label={t('desktopPicker.loadingPlaces')} />
                </div>
              )}
            </section>
          </div>
          <PickerFooter
            chosenName={chosen[0]?.name ?? currentName}
            chosenCount={chosen.length}
            isLinux={isLinux}
            note={note}
            noteId={noteId}
            acceptText={acceptText}
            isAcceptDisabled={!isReady || isOverLimit || busy === 'browse'}
            isAccepting={busy === 'accept'}
            isCancelDisabled={busy === 'accept'}
            problem={footerProblem(problem, errorContext, picker.accept, t)}
            onAccept={accept}
            onCancel={picker.cancel}
            onDismissProblem={picker.dismissProblem}
          />
          <LiveRegion />
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}

/** Tells the window when the sheet has left the screen, fade included. */
function Gone({ onGone }: { onGone(): void }) {
  const latest = useRef(onGone);
  latest.current = onGone;
  useEffect(() => () => latest.current(), []);
  return null;
}

/** The dimmed backdrop itself, as opposed to the sheet or the page under it. */
function isBackdrop(element: Element): boolean {
  const backdrop = styles.overlay;
  return backdrop !== undefined && element.classList.contains(backdrop);
}
