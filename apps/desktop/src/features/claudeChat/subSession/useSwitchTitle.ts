import { createContext, useContext } from 'react';
import { useTranslation } from 'react-i18next';
import type { ToolChild } from '../chatModel';
import { useChatStore } from '../chatStore';
import { NO_ROWS } from '../modelCatalog';
import { isSwitchCall } from './switchCall';
import { type SwitchTitle, switchTitle } from './switchWords';

/** The tab whose conversation the calls around are in; '' where they are in no tab's. */
export const SwitchTab = createContext('');

/** The words of a switch of sub-sessions, by the conversation's own names; null for any other call. */
export function useSwitchTitle(item: ToolChild | null): SwitchTitle | null {
  const { t } = useTranslation();
  const tabId = useContext(SwitchTab);
  const isSwitch = item !== null && isSwitchCall(item.tool);
  const models = useChatStore(
    (state) => (isSwitch ? state.chats[tabId]?.modelChoices : undefined) ?? NO_ROWS,
  );
  return isSwitch ? switchTitle(item, item.state === 'running', t, models) : null;
}
