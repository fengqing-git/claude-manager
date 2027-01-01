import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ENGINE_GLYPHS } from '@/features/engines/engineGlyphs';
import { enginesOf } from '@/features/engines/engineModel';
import { engineStateText, engineWho } from '@/features/engines/engineText';
import { useInstanceById } from '@/ipc/queries';
import type { ClaudeEngine, InstanceId } from '@/ipc/types';
import { Tooltip } from '@/ui/Tooltip';
import styles from './EngineMark.module.css';

/** The card works with another sign-in than its account does: a small mark, whose on hover. */
export function EngineMark({
  account,
  engine,
  onPress,
}: {
  account: InstanceId;
  engine: ClaudeEngine;
  onPress: () => void;
}) {
  const { t } = useTranslation();
  const view = useInstanceById(account);
  const Glyph = ENGINE_GLYPHS[engine];
  const name = t(`engine.name.${engine}`);
  const engines = view && enginesOf(view.status);
  const who =
    engines && (engineWho(t, engines[engine]) ?? engineStateText(t, engines, engine).text);
  return (
    <Tooltip
      content={who ? t('engine.picker.tip', { engine: name, email: who }) : name}
      placement="top"
    >
      <Button
        className={styles.mark}
        aria-label={t('engine.crew.mark', { engine: name })}
        excludeFromTabOrder
        onPress={onPress}
      >
        <Glyph aria-hidden="true" />
      </Button>
    </Tooltip>
  );
}
