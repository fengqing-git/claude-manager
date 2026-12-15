const PICTURE = /^data:image\/[a-z0-9.+-]+[;,]/i;

/**
 * Only a picture handed over as data reaches an `<img>`: never a web address, which would load
 * from outside, nor any other kind of data.
 */
export function imageSource(address: string | undefined): string | undefined {
  return address !== undefined && PICTURE.test(address) ? address : undefined;
}
