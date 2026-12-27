// The draft of a rule for a request that none took, from its entry in the request log (src/server/request_log.rs): its
// method and its path, whatever its parameters and its body. The rule goes after the others, which did not take the
// request either, so a condition is for the user to add. The rule form opens on it, and saves it like any other.

const MAX_NAME = 100;

/**
 * The sub-path that takes the path of this request and no other: `/` for the root of the service, and percent-encoded
 * where the matcher would read a parameter or a wildcard (`PatternSegment::read` in src/engine/matcher.rs), or where
 * the form would trim a space.
 */
function literalSubPath(path) {
  const segments = path
    .split('/')
    .filter(Boolean)
    .map((segment) =>
      segment === '*' ? '%2A' : segment.replace(/^:/, '%3A').replace(/^\{(.*)\}$/s, (_, name) => `%7B${name}%7D`),
    );
  return `/${segments.join('/')}`.replace(/\s$/, encodeURIComponent);
}

/** `names`: those of the rules of the service, which ignore the case. */
export function ruleFromRequest(log, names) {
  const sub_path = literalSubPath(log.captured.remaining_path);
  // Cut between two characters, never inside one that JavaScript counts as two.
  const base = [...`${log.method} ${sub_path}`].slice(0, MAX_NAME).join('').trim();
  const taken = new Set(names.map((name) => name.toLowerCase()));
  let name = base;
  for (let n = 2; taken.has(name.toLowerCase()); n++) name = `${base} (${n})`;
  return { name, method: log.method, sub_path };
}
