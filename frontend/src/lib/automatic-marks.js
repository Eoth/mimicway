// The mark automatic observation writes on a service or a rule it created (`automatic`, src/server/automatic.rs): which
// observation wrote it, and the fingerprint of what it wrote. An edit keeps the mark: the server compares the fingerprint
// and tells the change, so the item stays counted in the bounds of automatic mode and out of reach of its undo. A copy
// (clone) is the user's own: it carries no mark, nor do the rules of a copied service.
export function withoutMarks(item) {
  const copy = { ...item };
  delete copy.automatic;
  if (Array.isArray(copy.rules)) copy.rules = copy.rules.map((rule) => withoutMarks(rule));
  return copy;
}

// `payload` with the mark `edited` carries, when it carries one.
export function keepMark(payload, edited) {
  return edited?.automatic ? { ...payload, automatic: edited.automatic } : payload;
}
