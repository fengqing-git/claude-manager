import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { PushButton } from './PushButton';

const SAID_MS = 1600;

/** A window that never had the keyboard may not use the new way, so the old one stands by. */
async function copy(words: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(words);
    return true;
  } catch {
    const box = document.createElement('textarea');
    box.value = words;
    box.style.position = 'fixed';
    box.style.opacity = '0';
    document.body.append(box);
    box.select();
    const isCopied = document.execCommand('copy');
    box.remove();
    return isCopied;
  }
}

export function CopyButton({ words }: { words: string }) {
  const { t } = useTranslation();
  const [isCopied, setCopied] = useState(false);
  useEffect(() => {
    if (!isCopied) return;
    const timer = window.setTimeout(() => setCopied(false), SAID_MS);
    return () => window.clearTimeout(timer);
  }, [isCopied]);
  return (
    <PushButton onPress={() => void copy(words).then(setCopied)}>
      {isCopied ? t('notices.action.copied') : t('notices.action.copy')}
    </PushButton>
  );
}
