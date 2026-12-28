// The calls of one action of the application, put in order from the request log: what CallSequence.svelte draws, lists
// and exports. Calls that carry the same trace identifier (the `traceparent` header) are one action, wherever they are
// in the log. The others are one action as long as each arrives within `pause` milliseconds of the end of those before.

const startOf = (log) => log.timestamp - (log.duration_ms ?? 0);
/** A mock answered: drawn dashed, as an imitation is. Otherwise the call reached a real service, or got no answer. */
export const isImitation = (log) => log.mode === 'mock' || log.mode === 'collection';
export const isRelayed = (log) => log.mode === 'proxy' || log.mode === 'callback';

/** The actions, the latest first; `logs` in any order. Each has a `key` of its own and its `calls`, in order. */
export function actionsOf(logs, pause) {
  // The log gives the latest call first: at the same millisecond, the last one listed came first.
  const inOrder = [...logs].reverse().sort((a, b) => startOf(a) - startOf(b));
  const traced = new Map();
  const actions = [];
  let last = null;
  for (const log of inOrder) {
    const start = startOf(log);
    let action = log.trace ? traced.get(log.trace) : last;
    if (!action || (!log.trace && start - action.end > pause)) {
      action = { key: log.trace ?? `${start} ${actions.length}`, trace: log.trace ?? null, start, end: 0, calls: [] };
      actions.push(action);
      if (log.trace) traced.set(log.trace, action);
      else last = action;
    }
    action.end = Math.max(action.end, log.timestamp);
    action.calls.push({ log, start, number: action.calls.length + 1 });
  }
  return actions.sort((a, b) => b.start - a.start);
}

/** The names of the services an action called, in the order of their first call. */
export function servicesOf(action, nameOf) {
  return [...new Set(action.calls.map(({ log }) => nameOf(log)))];
}

// The places of the drawing, in the units of its viewBox.
const LANE = 220;
const MARGIN = 90;
const HEAD = 44;
const ROW = 58;
/** Characters of the code face, 7.3 wide in the smallest text, between two neighbouring lifelines. */
const CHARACTERS = Math.floor((LANE - 20) / 7.3);

const cut = (text, most) => {
  const characters = [...text];
  return characters.length > most ? `${characters.slice(0, most - 1).join('')}…` : text;
};

/** Where everything of the drawing of an action goes: `names` are its lifelines, the application first. */
export function layoutOf(action, names, nameOf) {
  const lanes = names.map((name, at) => ({ name: cut(name, 26), x: MARGIN + at * LANE }));
  const height = HEAD + action.calls.length * ROW + 16;
  const rows = action.calls.map(({ log, number }, at) => {
    const lane = lanes[names.indexOf(nameOf(log), 1)];
    const width = CHARACTERS * names.indexOf(nameOf(log), 1);
    const y = HEAD + at * ROW + 24;
    return { log, number, y, to: lane.x, from: MARGIN, request: cut(`${number}. ${log.method} ${log.path}`, width) };
  });
  return { lanes, rows, height, width: 2 * MARGIN + (names.length - 1) * LANE };
}
