/** The name the audio thread's script registers its processor under. */
export const SOUND_PROCESSOR = 'linux-sound';

/**
 * How many frames (100 ms) before its moment sound should be here, which takes up an uneven
 * delivery, that of a busy computer too; more once that was not enough. Videos wait as long:
 * Linux tells the apps.
 */
export const FIRST_LEAD = 4_800;

/** To the audio thread: sound as the shell sent it, or that what is there is to fall silent. */
export type ToProcessor = ArrayBuffer | 'hush';

/** From it: how many frames pass, on average, from sound's arrival until it is played. */
export type FromProcessor = number;
