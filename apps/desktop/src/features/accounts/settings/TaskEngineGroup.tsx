import { Check } from 'lucide-react';
import { useId } from 'react';
import { Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ENGINE_GLYPHS, ENGINES, useEngineText } from '@/features/buildPlace/engines';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { BuildPlace, InstanceView } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { SettingsGroup } from '@/ui/SettingsGroup';
import styles from './TaskEngineGroup.module.css';
import { useInstanceUpdate } from './useInstanceUpdate';

/**
 * The account's 任務引擎 in its settings, the same choice as under the chat box, so it can be
 * set without a conversation open, such as for 桌面版.
 */
export function TaskEngineGroup({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const text = useEngineText();
  const update = useInstanceUpdate(view);
  const { id, buildPlace } = view.instance;
  const aboutId = useId();
  const place = update.isPending ? (update.pendingPatch?.buildPlace ?? buildPlace) : buildPlace;

  const pick = (target: BuildPlace) => {
    if (target === buildPlace) return;
    void update.applyAsync({ buildPlace: target }).then(
      () => announce(text.changed(target)),
      () => {},
    );
  };

  return (
    <>
      <SettingsGroup title={t('chat.build.header')} footer={t('accountSettings.taskEngine.footer')}>
        <RadioGroup
          aria-label={t('chat.build.header')}
          value={place}
          onChange={(next) => pick(next as BuildPlace)}
          className={styles.options}
        >
          {ENGINES.map((item) => {
            const Glyph = ENGINE_GLYPHS[item];
            return (
              <Radio
                key={item}
                value={item}
                className={styles.option}
                data-place={item}
                aria-describedby={`${aboutId}-${item}`}
              >
                {({ isSelected }) => (
                  <>
                    <span className={styles.tile} aria-hidden="true">
                      <Glyph />
                    </span>
                    <span className={styles.name}>{text.name(item)}</span>
                    <span className={styles.tag} aria-hidden="true">
                      {text.tag(item)}
                    </span>
                    {/* The row shows no explanation; assistive tech still reads one as the
                        description. Hidden, it stays out of the name the label gives. */}
                    <span id={`${aboutId}-${item}`} hidden>
                      {text.about(item)}
                    </span>
                    <Check
                      className={styles.check}
                      data-on={isSelected || undefined}
                      aria-hidden="true"
                    />
                  </>
                )}
              </Radio>
            );
          })}
        </RadioGroup>
      </SettingsGroup>
      {update.error && <ErrorNotice error={update.error} instanceId={id} />}
    </>
  );
}
