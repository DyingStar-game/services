/**
 * A picture a client sends as base64 (a bug report's capture, an asset review's), turned into a
 * file Discord can take. Only JPEG and PNG pass, told by their first bytes, never by a name the
 * client gives.
 */

export interface ImageAttachment {
  blob: Blob;
  /** `<stem>.jpg` or `<stem>.png`. */
  name: string;
}

const PNG_SIGNATURE = Buffer.from('\x89PNG\r\n\x1a\n', 'latin1');

/**
 * [base64] as an attachment named after [stem]; null when it is not a JPEG or a PNG, or weighs
 * more than [maxBytes] once decoded.
 */
export function imageAttachment(base64: string, stem: string, maxBytes: number): ImageAttachment | null {
  const bytes = Buffer.from(base64, 'base64');
  const jpeg = bytes.length > 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff;
  const png = bytes.length > 8 && bytes.subarray(0, 8).equals(PNG_SIGNATURE);
  if ((!jpeg && !png) || bytes.length > maxBytes) return null;
  return {
    blob: new Blob([bytes], { type: jpeg ? 'image/jpeg' : 'image/png' }),
    name: `${stem}.${jpeg ? 'jpg' : 'png'}`,
  };
}
