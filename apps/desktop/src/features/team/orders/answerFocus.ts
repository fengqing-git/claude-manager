import { create } from 'zustand';

/** A task whose answer field should take the focus once its details show, as 「回答」 on a row asks. */
export const useAnswerFocus = create<{ job: string | null }>()(() => ({ job: null }));

export const focusAnswer = (job: string) => useAnswerFocus.setState({ job });

export const clearAnswerFocus = () => useAnswerFocus.setState({ job: null });
