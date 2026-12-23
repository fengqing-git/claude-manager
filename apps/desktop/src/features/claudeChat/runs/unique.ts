/** Each value once, in the order it first came. */
export const unique = (values: readonly string[]) => [...new Set(values)];
