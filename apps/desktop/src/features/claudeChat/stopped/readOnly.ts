import { createContext } from 'react';

/**
 * Whether the conversation around it is only read here: it is over, or goes on in another window.
 * No row offers to send anything then; it would reach whoever has the conversation now.
 */
export const ReadOnlyContext = createContext(false);
