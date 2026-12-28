// JSON whose whole numbers stay as they are written. `JSON.parse` rounds those past 2^53, which the server keeps: an
// identifier of 64 bits, in an item of a collection. Here such a number is a raw JSON text (`JSON.rawJSON`), which
// `JSON.stringify` writes as it was; a browser without it (before 2025) rounds. No text may be made of one (`${n}` throws):
// the items are only sent back, or written by `JSON.stringify`.
const LONG = /\d{16}/;
const WHOLE = /^-?\d+$/;

export function parseExact(text) {
  if (!JSON.rawJSON || !LONG.test(text)) return JSON.parse(text);
  return JSON.parse(text, (_, value, context) =>
    typeof value === 'number' && !Number.isSafeInteger(value) && WHOLE.test(context.source)
      ? JSON.rawJSON(context.source)
      : value,
  );
}

/** Whether a value read by `parseExact` is a number that JavaScript cannot hold. */
export const isLongNumber = (value) => JSON.isRawJSON?.(value) ?? false;
