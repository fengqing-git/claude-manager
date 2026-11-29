import { useState } from 'react';
import type { ApiError, ProxyLinkPreview } from '@/ipc/types';
import { type ParsedProxy, parseProxyInput } from './parseProxyInput';
import { looksLikeProxyLink } from './proxyLink';
import { useLinkReader } from './useLinkReader';

export type PasteState = 'idle' | 'reading' | 'filled' | 'linked' | 'unreadable' | 'failed';

export interface ProxyPasteOptions {
  /** Send SOCKS5 addresses to the background service too, as a link (a saved link proxy). */
  readsEverythingAsLink: boolean;
  onFields: (parsed: ParsedProxy) => void;
  onLink: (link: string, preview: ProxyLinkPreview) => void;
}

/**
 * The paste field: a SOCKS5 address fills the fields at once; a share link or Xray JSON goes to
 * the background service, which says what it describes. Either way the field empties.
 */
export function useProxyPaste({ readsEverythingAsLink, onFields, onLink }: ProxyPasteOptions) {
  const [text, setText] = useState('');
  const [state, setState] = useState<'idle' | 'filled' | 'linked' | 'unreadable'>('idle');
  const reader = useLinkReader();

  /** `source` is what was pasted when the field can't hold it as is (several lines). */
  const change = (value: string, isPaste = false, source = value) => {
    setText(value);
    setState('idle');
    const trimmed = source.trim();
    if (!trimmed) {
      reader.reset();
      return;
    }
    const fields = parseProxyInput(trimmed);
    if (fields && !readsEverythingAsLink) {
      reader.reset();
      onFields(fields);
      setText('');
      setState('filled');
      return;
    }
    if (!fields && !looksLikeProxyLink(trimmed)) {
      reader.reset();
      return;
    }
    void reader.read(trimmed, isPaste).then((preview) => {
      if (!preview) return;
      onLink(trimmed, preview);
      setText('');
      setState('linked');
    });
  };

  const reading = reader.reading;
  const current: PasteState =
    reading.state === 'reading' ? 'reading' : reading.state === 'failed' ? 'failed' : state;

  return {
    text,
    state: current,
    /** Why the background service refused the link. */
    error: reading.state === 'failed' ? reading.error : (null as ApiError | null),
    isReading: reading.state === 'reading',
    /** A paste is read at once; typing waits for a pause. */
    change: (value: string, isPaste: boolean) => change(value, isPaste),
    /**
     * Takes a paste of several lines (pretty-printed JSON, a WireGuard file) whole, since a
     * one-line field drops its line breaks. False leaves a one-line paste to the field.
     */
    pasteLines: (pasted: string): boolean => {
      if (!/[\r\n]/.test(pasted)) return false;
      change(pasted.replace(/\s*[\r\n]+\s*/g, ' ').trim(), true, pasted);
      return true;
    },
    blur: () => {
      if (text.trim() && current === 'idle') setState('unreadable');
    },
    clear: () => {
      reader.reset();
      setText('');
      setState('idle');
    },
  };
}

export type ProxyPaste = ReturnType<typeof useProxyPaste>;
