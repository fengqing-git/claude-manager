import { Check, Copy } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Button, type ButtonProps } from './Button';
import { IconButton } from './IconButton';

export interface CopyButtonProps extends Omit<ButtonProps, 'onPress' | 'children' | 'icon'> {
  /** Copies the text; the button confirms once it resolves. */
  onCopy: () => Promise<void> | void;
  /** Names what gets copied, such as 「複製指令」. */
  label?: string;
  /** Shows the label beside the icon instead of only in a tooltip. */
  showLabel?: boolean;
  /** Without a label: the tooltip opens with 「已複製」 for a moment after copying. */
  confirmsInTooltip?: boolean;
}

const CONFIRM_MILLISECONDS = 1600;

/** Copies text and briefly shows a check mark so the person knows it worked. */
export function CopyButton({
  onCopy,
  label,
  showLabel = false,
  confirmsInTooltip = false,
  ...props
}: CopyButtonProps) {
  const { t } = useTranslation();
  const [copied, setCopied] = useState(false);
  const [isHovered, setHovered] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), CONFIRM_MILLISECONDS);
    return () => window.clearTimeout(timer);
  }, [copied]);
  const text = copied ? t('common.copied') : (label ?? t('common.copy'));
  const press = async () => {
    await onCopy();
    setCopied(true);
  };
  if (showLabel) {
    return (
      <Button {...props} icon={copied ? <Check /> : <Copy />} onPress={() => void press()}>
        {text}
      </Button>
    );
  }
  return (
    <IconButton
      {...props}
      label={text}
      icon={copied ? <Check /> : <Copy />}
      tooltip={
        confirmsInTooltip ? { isOpen: copied || isHovered, onOpenChange: setHovered } : undefined
      }
      onPress={() => void press()}
    />
  );
}
