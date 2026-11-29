// Reed–Solomon error correction over GF(256) with the QR polynomial x^8 + x^4 + x^3 + x^2 + 1.

const FIELD_POLYNOMIAL = 0x11d;

/** Product of two field elements, by Russian peasant multiplication. */
export function fieldMultiply(x: number, y: number): number {
  let product = 0;
  for (let bit = 7; bit >= 0; bit -= 1) {
    product = (product << 1) ^ ((product >>> 7) * FIELD_POLYNOMIAL);
    product ^= ((y >>> bit) & 1) * x;
  }
  return product;
}

/**
 * Coefficients of (x - α^0)(x - α^1)…(x - α^(degree-1)), highest power first and the leading 1
 * left out, as the remainder below expects.
 */
export function generatorPolynomial(degree: number): number[] {
  const result = new Array<number>(degree).fill(0);
  result[degree - 1] = 1;
  let root = 1;
  for (let step = 0; step < degree; step += 1) {
    for (let index = 0; index < degree; index += 1) {
      result[index] = fieldMultiply(result[index] ?? 0, root) ^ (result[index + 1] ?? 0);
    }
    root = fieldMultiply(root, 0x02);
  }
  return result;
}

/** The error correction codewords for `data`: its remainder by the generator. */
export function eccRemainder(data: readonly number[], generator: readonly number[]): number[] {
  const result = new Array<number>(generator.length).fill(0);
  for (const value of data) {
    const factor = value ^ (result.shift() ?? 0);
    result.push(0);
    for (let index = 0; index < generator.length; index += 1) {
      result[index] = (result[index] ?? 0) ^ fieldMultiply(generator[index] ?? 0, factor);
    }
  }
  return result;
}
