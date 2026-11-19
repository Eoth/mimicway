// How the list of services shows each service: detailed (a full card each) or compact (a line each, which unfolds
// into its card). The choice is kept in the browser like the theme (lib/theme.js): a preference of display, holding
// nothing of the configuration. Which services are unfolded is kept in memory only, like the expanded groups
// (group-expansion-state.svelte.js), so that a service stays unfolded on the way back from its page.

export const SERVICE_VIEW_KEY = 'mimicway-service-view';

function savedView() {
  try {
    return localStorage.getItem(SERVICE_VIEW_KEY) === 'compact' ? 'compact' : 'detailed';
  } catch {
    // Storage blocked (private mode, policy): the detailed view, as before the choice existed.
    return 'detailed';
  }
}

let view = $state(savedView());
let unfolded = $state(new Set());

export function isCompactView() {
  return view === 'compact';
}

export function setCompactView(compact) {
  view = compact ? 'compact' : 'detailed';
  try {
    localStorage.setItem(SERVICE_VIEW_KEY, view);
  } catch {
    // Not saved: the choice holds until the page is reloaded.
  }
}

// A service is named by its group and its name: two groups may hold services of the same name.
function key(groupName, name) {
  return JSON.stringify([groupName ?? null, name]);
}

export function isServiceUnfolded(groupName, name) {
  return unfolded.has(key(groupName, name));
}

export function setServiceUnfolded(groupName, name, value) {
  const k = key(groupName, name);
  if (unfolded.has(k) === value) return;
  const next = new Set(unfolded);
  if (value) {
    next.add(k);
  } else {
    next.delete(k);
  }
  unfolded = next;
}

// Back to the saved choice with every service folded; tests call it so that each case starts the same.
export function resetServiceViewState() {
  view = savedView();
  unfolded = new Set();
}
