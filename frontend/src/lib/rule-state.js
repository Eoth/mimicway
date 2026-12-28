// What a rule says of the state of its service (`RuleState`, src/models/mod.rs; src/server/states.rs says how the
// service moves).

/** The state every service starts in (`START`). */
export const START = 'start';

/** The states the rules name, the one a service starts in first. */
export function statesOf(rules) {
  const named = (rules ?? []).flatMap(({ state }) => [state?.only_in, state?.go_to]);
  return [...new Set([START, ...named.filter(Boolean)])];
}

/** The three fields of the form as the rule keeps them; undefined when they say nothing. */
export function ruleState({ onlyIn, goTo, after }) {
  const [only_in, go_to] = [onlyIn.trim(), goTo.trim()];
  if (!only_in && !go_to) return undefined;
  const count = Math.max(1, Math.floor(Number(after)) || 1);
  return { ...(only_in && { only_in }), ...(go_to && { go_to, ...(count > 1 && { after: count }) }) };
}
