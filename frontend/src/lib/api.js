// Client of the Mimicway management API. With authentication on, every request carries the user's access token, and a
// 401 to one signs the user out. In development, Vite's proxy forwards /api to http://localhost:7342.
//
// Requests go to /api/... on the origin that served the UI, unless /runtime-config.json gives another base URL
// (runtime-config.js): the infrastructure may route the API to another origin than the UI.
import { auth, logout } from './auth.svelte.js';
import { parseExact } from './exact-json.js';
import { getApiBaseUrl } from './runtime-config.js';
import { t, getLocale } from './i18n.svelte.js';

const BASE = '/api';

/** The answer of the server, whatever its status; a body that is a file is sent as it is. */
async function ask(method, path, body) {
  const opts = {
    method,
    // The server words its error messages in the language of the interface.
    headers: { 'Content-Type': 'application/json', 'Accept-Language': getLocale() },
  };
  if (auth.token) {
    opts.headers['Authorization'] = `Bearer ${auth.token}`;
  }
  if (body instanceof Blob) {
    delete opts.headers['Content-Type'];
    opts.body = body;
  } else if (body !== undefined) {
    opts.body = JSON.stringify(body);
  }
  const res = await fetch(`${getApiBaseUrl()}${BASE}${path}`, opts);
  // Without a token there is no session to end: a refused sign-in says why it was refused.
  if (res.status === 401 && auth.enabled && auth.token) {
    logout();
    throw new Error(t('Session expired, please sign in again'));
  }
  return res;
}

async function request(method, path, body) {
  return read(await ask(method, path, body));
}

async function read(res) {
  if (!res.ok) {
    let msg = `${res.status} ${res.statusText}`;
    try {
      const body = await res.json();
      if (body.error) msg = body.error;
    } catch {}
    throw new Error(msg);
  }
  if (res.status === 204) return null;
  return parseExact(await res.text());
}

// The version of the server that answers. Needs a token when authentication is on: asked once signed in.
export function getVersion() {
  return request('GET', '/version');
}

// Where the mocks come from, and what is wrong with their files.
export function getConfigSource() {
  return request('GET', '/config/source');
}

export function reloadConfig() {
  return request('POST', '/config/reload');
}

// Auth
export function getAuthStatus() {
  return request('GET', '/auth/status');
}

export function login(username, password) {
  return request('POST', '/auth/login', { username, password });
}

/** The address of the provider's page, and what the browser keeps until it is back (sign-in.js). */
export function startSignIn() {
  return request('POST', '/auth/start');
}

export function finishSignIn(back) {
  return request('POST', '/auth/finish', back);
}

/** Ends the session on the server: the token of the page opens nothing more. */
export function endSession() {
  return request('POST', '/auth/logout');
}

export function validateToken(token) {
  return request('POST', '/auth/validate', { token });
}

export function getMe() {
  return request('GET', '/auth/me');
}

// API tokens (src/auth/tokens.rs)
export function getTokens() {
  return request('GET', '/tokens');
}

/** The answer holds `secret`, which the server never says again. */
export function createToken(token) {
  return request('POST', '/tokens', token);
}

export function revokeToken(name) {
  return request('DELETE', `/tokens/${encodeURIComponent(name)}`);
}

// The audit log (src/store/audit.rs), for super-admins: `{ entries, before, kept }`, the latest first.
export function getAudit(before = null) {
  return request('GET', before === null ? '/audit' : `/audit?before=${before}`);
}

/** The whole log, one JSON object per line, the oldest first. */
export async function exportAudit() {
  const res = await ask('GET', '/audit/export');
  return res.ok ? res.text() : read(res);
}

// Services
//
// A service is identified by its group and its name together: two groups may each hold a service of the same name.
// Every service path is built by `servicePath`: `/groups/:group/services/:name...` for a service in a group,
// `/services/:name...` for an ungrouped one.
function servicePath(name, groupName, suffix = '') {
  return groupName
    ? `/groups/${encodeURIComponent(groupName)}/services/${encodeURIComponent(name)}${suffix}`
    : `/services/${encodeURIComponent(name)}${suffix}`;
}

export function getServices() {
  return request('GET', '/services');
}

export function getService(name, groupName = null) {
  return request('GET', servicePath(name, groupName));
}

export function createService(service) {
  return request('POST', '/services', service);
}

// Reads the description of an API into a draft: nothing is created.
export function readOpenApi(document) {
  return request('POST', '/import/openapi', { document });
}

export function readWsdl(files) {
  return request('POST', '/import/wsdl', { files });
}

export function updateService(name, groupName, service) {
  return request('PUT', servicePath(name, groupName), service);
}

export function deleteService(name, groupName = null) {
  return request('DELETE', servicePath(name, groupName));
}

export function toggleService(name, groupName, isMocked) {
  return request('PUT', servicePath(name, groupName, '/toggle'), { is_mocked: isMocked });
}

export function pingService(name, groupName = null) {
  return request('POST', servicePath(name, groupName, '/ping'));
}

export function reorderRules(serviceName, groupName, order) {
  return request('PUT', servicePath(serviceName, groupName, '/rules/reorder'), { order });
}

// Observation of the proxied traffic of a service in proxy mode, turned on and off by the user (in automatic mode, the
// server also turns it on for the services it creates).
// getObservationStatus() lists every observed service the user can access (the server filters them); there is no
// status endpoint for a single service, the component filters the list.
// `mode` is "manual" (nothing created without a click) or "automatic" (decision 4: the relay sends the application
// through Mimicway, services and rules are created and saved by the server).
export function observeService(name, groupName = null, mode = 'manual') {
  return request('POST', servicePath(name, groupName, '/observe'), { mode });
}

// Switches an automatic observation to manual mode and removes what it wrote that nobody changed since.
export function undoAutomaticObservation(name, groupName = null) {
  return request('POST', servicePath(name, groupName, '/observe/undo'));
}

export function unobserveService(name, groupName = null) {
  return request('DELETE', servicePath(name, groupName, '/observe'));
}

export function getObservationStatus() {
  return request('GET', '/observation/status');
}

// Computed by the server at each call, nothing cached, from the exchanges captured while the service was observed (the
// latest few per endpoint, in memory only). The `outcome` of each entry is "Unconditional" (one rule, without
// condition), "Echo" (one rule whose response repeats one request value), "Conditional" (one rule per value of the
// field that explains the differences), "Rules" (rules that say more than those three could: an operation, calls set
// aside, several conditions, several repeated values or a script; each rule read by `conditions` and `script`) or
// "VarianceUnexplained" (a diagnosis only, nothing to suggest).
export function getServiceSuggestions(name, groupName = null) {
  return request('GET', servicePath(name, groupName, '/suggestions'));
}

export function getLinkedBackends(name, groupName = null) {
  return request('GET', servicePath(name, groupName, '/linked-backends'));
}

// The calls observation kept for a service, the most recent first: each relayed exchange, and each relay that got no
// response (`failure` says why), with its request. One call, whole, by its `id`; a call no longer kept answers 404.
export function getObservedCalls(name, groupName = null) {
  return request('GET', servicePath(name, groupName, '/observed-calls'));
}

export function getObservedCall(name, groupName, id) {
  return request('GET', servicePath(name, groupName, `/observed-calls/${encodeURIComponent(id)}`));
}

// Sends the last requests the rules answered to the real service, and compares its answers with theirs. `methods`: those
// sent besides GET and HEAD; `authorization`: the header of that name, for this comparison only.
export function compareWithReal(name, groupName, { methods = [], authorization = '' } = {}) {
  return request('POST', servicePath(name, groupName, '/drift'), { methods, authorization });
}

// Recording of a service in proxy mode: every exchange it relays, kept in memory by the server until it is saved as rules
// (`replace`: instead of the rules the service has; `mock`: the service then answers with its rules) or discarded.
// getRecording() says what it holds and the rules it would become; `recording` is false when there is none.
export function startRecording(name, groupName = null) {
  return request('POST', servicePath(name, groupName, '/recording'));
}

export function discardRecording(name, groupName = null) {
  return request('DELETE', servicePath(name, groupName, '/recording'));
}

export function getRecording(name, groupName = null) {
  return request('GET', servicePath(name, groupName, '/recording'));
}

// What the fields of one name become in the rules of a recording: a kind of fake data, 'kept' (as they are) or 'detected'
// (Mimicway decides again).
export function chooseRecordedField(name, groupName, field, becomes) {
  return request('PUT', servicePath(name, groupName, '/recording/fields'), { field, as: becomes });
}

export function saveRecording(name, groupName, { replace = false, mock = false } = {}) {
  return request('POST', servicePath(name, groupName, '/recording/save'), { replace, mock });
}

// Config
export function getConfig() {
  return request('GET', '/config');
}

export function putConfig(config) {
  return request('PUT', '/config', config);
}

/** Keeps a file for a rule to answer with; `sha256` names it from then on. */
export function sendFile(file) {
  return request('POST', '/files', file);
}

/** The bytes of a file a rule answers with, or null when it is not on this server. */
export async function readFile(sha256) {
  const res = await ask('GET', `/files/${sha256}`);
  if (res.status === 404) return null;
  return res.ok ? res.blob() : read(res);
}

/** Whether a file is on this server: a configuration brought from elsewhere may name one that is not. */
export async function isFileHere(sha256) {
  return (await ask('HEAD', `/files/${sha256}`)).status !== 404;
}

/** What adding a configuration file here would do, item by item: nothing changes. */
export function compareConfig(config) {
  return request('POST', '/config/compare', config);
}

export function getLogs(limit = 50) {
  return request('GET', `/logs?limit=${limit}`);
}

/** Clears the log and the counts of `getHits`, for the services the user can see. */
export function clearLogs() {
  return request('DELETE', '/logs');
}

/** How many requests each rule of a service took, and how many none did: `{ rules: { name: count }, unmatched }`. */
export function getHits(name, groupName = null) {
  return request('GET', servicePath(name, groupName, '/hits'));
}

// Rule tester: runs a draft rule, saved or not, against a request taken from the log, and changes nothing. The
// endpoint is stateless and loads no service, hence no servicePath().
export function testRule(payload) {
  return request('POST', '/rule-test', payload);
}

// Why a request of the log got its answer: `{ rules, answered, request }`, the rules of its service as read, the name of
// the rule that answered (null: the nearest one is looked for) and the request. Stateless like the rule tester.
export function explainAnswer(payload) {
  return request('POST', '/rule-explanation', payload);
}

// Rule conflict detector, called when a rule is saved (RuleForm): compares the draft with the other rules of the
// service, sent in the payload, and reports obvious overlaps (same conditions, or conditions included in others). The
// user may save anyway, and a failed check saves without asking. Stateless like /rule-test, hence no servicePath().
export function checkRuleConflicts(payload) {
  return request('POST', '/rule-conflicts', payload);
}

// Messaging (Kafka). These routes answer 404 on a binary built without the "messaging-kafka" feature: callers handle
// that failure (App.svelte checks at startup).
export function getMessagingStatus() {
  return request('GET', '/messaging/status');
}

export function getMessagingLogs(limit = 200) {
  return request('GET', `/messaging/logs?limit=${limit}`);
}

export function simulateMessage(topic, payload, headers = {}) {
  return request('POST', '/messaging/simulate', { topic, payload, headers });
}

export function validateScript(script) {
  return request('POST', '/script/validate', { script });
}

// Raw TCP (binary protocols other than HTTP, mocks only, no proxy). These routes answer 404 on a binary built without
// the "tcp-mock" feature, handled like messaging (App.svelte). With authentication on, any signed-in user may read
// them; only super-admins may change the services.
export function getTcpStatus() {
  return request('GET', '/tcp/status');
}

export function getTcpServices() {
  return request('GET', '/tcp/services');
}

export function createTcpService(service) {
  return request('POST', '/tcp/services', service);
}

export function updateTcpService(name, service) {
  return request('PUT', `/tcp/services/${encodeURIComponent(name)}`, service);
}

export function deleteTcpService(name) {
  return request('DELETE', `/tcp/services/${encodeURIComponent(name)}`);
}

export function resetConfig() {
  return request('DELETE', '/config/reset');
}

export function getBackups() {
  return request('GET', '/config/backups');
}

export function restoreBackup(filename) {
  return request('POST', `/config/restore/${encodeURIComponent(filename)}`);
}

// Groups
export function getGroups() {
  return request('GET', '/groups');
}

export function createGroup(group) {
  return request('POST', '/groups', group);
}

export function updateGroup(name, group) {
  return request('PUT', `/groups/${encodeURIComponent(name)}`, group);
}

export function deleteGroup(name) {
  return request('DELETE', `/groups/${encodeURIComponent(name)}`);
}

export function updateGroupTables(name, tables) {
  return request('PUT', `/groups/${encodeURIComponent(name)}/tables`, { tables });
}

export function updateGroupSituations(name, situations) {
  return request('PUT', `/groups/${encodeURIComponent(name)}/situations`, { situations });
}

/** The situation that is on, by group (src/server/situations.rs). */
export function getSituationsOn() {
  return request('GET', '/situations');
}

/** `situation`: null for the usual responses. */
export function turnSituationOn(name, situation) {
  return request('PUT', `/groups/${encodeURIComponent(name)}/situation`, { situation });
}

export function updateGroupMembers(name, members) {
  return request('PUT', `/groups/${encodeURIComponent(name)}/members`, members);
}

/** How many items each collection of a service holds, `[{ path, count }]` (src/server/collections.rs). */
export function getCollections(name, groupName = null) {
  return request('GET', servicePath(name, groupName, '/collections'));
}

/** Puts the items of the start back; the same answer. */
export function resetCollections(name, groupName = null) {
  return request('POST', servicePath(name, groupName, '/collections/reset'));
}

/** The state a service is in, `{ state, known }`: `known` holds those its rules name (src/server/states.rs). */
export function getState(name, groupName = null) {
  return request('GET', servicePath(name, groupName, '/state'));
}

export function setState(name, groupName, state) {
  return request('PUT', servicePath(name, groupName, '/state'), { state });
}
