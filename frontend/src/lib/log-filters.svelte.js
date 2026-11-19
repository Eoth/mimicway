// The filters of the request log and of the Kafka message log. Kept in a module rather than in the components: a
// module is loaded once per page, so a filter survives leaving its log (to edit the service it shows) and coming
// back, where a $state of the component would start over at each mount.
//
// In memory only, on purpose: never written to the browser's storage, since a path or a topic filter can hold an
// identifier or a personal value of the traffic; a reload of the page forgets them.

export const requestLogFilters = $state({ service: '', mode: '', status: '', text: '', time: '' });

export const messagingLogFilters = $state({ direction: '', matched: '', text: '' });

// How many filters of `filters` are set.
export function activeFilterCount(filters) {
  return Object.values(filters).filter(Boolean).length;
}

// Unsets every filter of `filters`.
export function clearFilters(filters) {
  for (const key of Object.keys(filters)) filters[key] = '';
}

// Forgets every filter of both logs; tests call it so that each case starts with none.
export function resetLogFilters() {
  clearFilters(requestLogFilters);
  clearFilters(messagingLogFilters);
}
