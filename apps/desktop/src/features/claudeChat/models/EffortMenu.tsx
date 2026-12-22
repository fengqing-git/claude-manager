import { Menu, MenuSection, SubmenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import {
  ChatMenuHeader,
  ChatMenuItem,
  ChatMenuSeparator,
  ChatPopover,
  menuClass,
  type RowState,
} from '../kit/ChatMenu';
import { effortName } from '../modelCatalog';

export const EFFORT_ROW = ':effort';
/** No effort is called so: the switch beside them is told apart. */
const ULTRACODE_ROW = ':ultracode';

/** The efforts the model takes, and Ultracode under them. */
export function EffortMenu({
  efforts,
  current,
  state,
  isUltracode,
  isRunning,
  onPick,
  onToggleUltracode,
}: {
  efforts: readonly string[];
  current: string | null;
  state: RowState;
  isUltracode: boolean;
  isRunning: boolean;
  onPick: (level: string) => void;
  onToggleUltracode: () => void;
}) {
  const { t } = useTranslation();
  return (
    <SubmenuTrigger>
      <ChatMenuItem
        id={EFFORT_ROW}
        label={t('chat.effort.label')}
        current={current ? effortName(current, t) : undefined}
      />
      <ChatPopover offset={6} width={200}>
        <Menu
          aria-label={t('chat.effort.label')}
          className={menuClass}
          selectionMode="single"
          disallowEmptySelection
          selectedKeys={current ? [current] : []}
          onAction={(key) => {
            if (key === ULTRACODE_ROW) onToggleUltracode();
            else onPick(String(key));
          }}
        >
          {efforts.length > 0 && (
            <MenuSection aria-label={t('chat.effort.header')}>
              <ChatMenuHeader>{t('chat.effort.header')}</ChatMenuHeader>
              {efforts.map((level) => (
                <ChatMenuItem key={level} id={level} label={effortName(level, t)} {...state} />
              ))}
            </MenuSection>
          )}
          {efforts.length > 0 && <ChatMenuSeparator />}
          <MenuSection
            aria-label={t('chat.effort.ultracode')}
            selectionMode="multiple"
            selectedKeys={isUltracode ? [ULTRACODE_ROW] : []}
          >
            <ChatMenuItem
              id={ULTRACODE_ROW}
              label={t('chat.effort.ultracode')}
              isAccent
              isDisabled={isRunning}
              hint={isRunning ? t('chat.effort.ultracodeBusy') : undefined}
            />
          </MenuSection>
        </Menu>
      </ChatPopover>
    </SubmenuTrigger>
  );
}
