// Fails when a Kubernetes overlay of k8s/ would deploy Mimicway open to the network. Each overlay is rendered with
// `kubectl kustomize`, then:
// - an overlay that routes traffic to it (Ingress, Gloo Edge VirtualService) must turn authentication on and serve
//   that route over TLS: tokens and passwords cross it, and without authentication whoever reaches it changes every
//   mock and uses the proxy;
// - every overlay keeps the pod's egress to name resolution (a NetworkPolicy whose rules all name port 53), so that the
//   proxy reaches only what a deployment allows next to it;
// - every overlay keeps the pod without a service account token and under the runtime's default seccomp profile.
// Every directory of k8s/ with a kustomization.yaml but base/ is an overlay: a new one is checked without being listed.
//
// The Helm chart (charts/mimicway) is held to the same manifests: rendered with nothing but the settings of a sign-in,
// which it requires, it must give what k8s/base gives, but for what Helm adds (CHART_ADDS). With every option of
// scripts/chart-every-option.yaml, its pod keeps the same security. It refuses the settings that would open it
// (REFUSED), takes one way to sign in and one only (signInCases), and carries the version of Cargo.toml, which is also
// the tag of the image it runs.
// Run with: node scripts/check-k8s-defaults.mjs (kubectl and helm on the PATH); its tests: node --test
// scripts/*.test.mjs
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

/**
 * Reads the YAML that kustomize writes: block mappings and sequences, plain or quoted scalars, empty `[]` and `{}`.
 * Anything else (flow collections, block scalars, anchors) throws, so that a check never passes on a misread file.
 */
export function parseDocuments(text) {
  return text
    .split(/^---$/m)
    .map((part) =>
      part
        .split('\n')
        .filter((line) => line.trim() !== '' && !line.trimStart().startsWith('#'))
        .map((line) => ({ indent: line.length - line.trimStart().length, text: line.trim() })),
    )
    .filter((lines) => lines.length > 0)
    .map((lines) => {
      const cursor = { lines, at: 0 };
      const value = parseBlock(cursor, lines[0].indent);
      if (cursor.at < lines.length) throw new Error(`unexpected line: ${lines[cursor.at].text}`);
      return value;
    });
}

function parseBlock(cursor, indent) {
  const line = cursor.lines[cursor.at];
  return line.text.startsWith('- ') || line.text === '-' ? parseSequence(cursor, indent) : parseMapping(cursor, indent);
}

function parseMapping(cursor, indent) {
  const map = {};
  while (cursor.at < cursor.lines.length) {
    const line = cursor.lines[cursor.at];
    if (line.indent !== indent || line.text.startsWith('- ')) break;
    const match = /^("[^"]*"|'[^']*'|[^:]+):(?: (.*))?$/.exec(line.text);
    if (!match) throw new Error(`not a key: ${line.text}`);
    const key = scalar(match[1]);
    cursor.at += 1;
    if (match[2] !== undefined && match[2] !== '') {
      map[key] = scalar(match[2]);
      continue;
    }
    const next = cursor.lines[cursor.at];
    if (next && next.indent > indent) map[key] = parseBlock(cursor, next.indent);
    else if (next && next.indent === indent && next.text.startsWith('- ')) map[key] = parseSequence(cursor, indent);
    else map[key] = null;
  }
  return map;
}

function parseSequence(cursor, indent) {
  const items = [];
  while (cursor.at < cursor.lines.length) {
    const line = cursor.lines[cursor.at];
    if (line.indent !== indent || !line.text.startsWith('- ')) break;
    const rest = line.text.slice(2);
    if (/^("[^"]*"|'[^']*'|[^:"']+):(?: |$)/.test(rest)) {
      // "- key: value" opens a mapping whose keys are aligned on the text after the dash.
      cursor.lines[cursor.at] = { indent: indent + 2, text: rest };
      items.push(parseMapping(cursor, indent + 2));
    } else {
      items.push(scalar(rest));
      cursor.at += 1;
    }
  }
  return items;
}

function scalar(raw) {
  const text = raw.trim();
  if (text === '[]') return [];
  if (text === '{}') return {};
  if (/^".*"$/.test(text)) return JSON.parse(text);
  if (/^'.*'$/.test(text)) return text.slice(1, -1).replaceAll("''", "'");
  if (/^[[{|>&*!]/.test(text)) throw new Error(`unsupported YAML: ${text}`);
  return text;
}

const ROUTING_KINDS = ['Ingress', 'VirtualService'];

/** The problems of one rendered overlay, `name` being its directory. */
export function checkOverlay(name, documents) {
  const problems = [];
  const ofKind = (kind) => documents.filter((doc) => doc?.kind === kind);
  const config = ofKind('ConfigMap').find((doc) => doc.metadata?.name === 'mimicway-config');
  const routes = documents.filter((doc) => ROUTING_KINDS.includes(doc?.kind));

  if (routes.length > 0 && config?.data?.AUTH_ENABLED !== 'true') {
    problems.push(`${name}: routes traffic to Mimicway without AUTH_ENABLED: "true"`);
  }
  for (const route of routes) {
    const tls =
      route.kind === 'Ingress' ? (route.spec?.tls ?? []).length > 0 : Boolean(route.spec?.sslConfig?.secretRef?.name);
    if (!tls) problems.push(`${name}: ${route.kind} ${route.metadata?.name} is served without TLS`);
  }

  const egress = ofKind('NetworkPolicy').filter(
    (doc) =>
      doc.spec?.podSelector?.matchLabels?.['app.kubernetes.io/name'] === 'mimicway' &&
      (doc.spec?.policyTypes ?? []).includes('Egress'),
  );
  if (egress.length === 0) problems.push(`${name}: no NetworkPolicy restricts the egress of the pod`);
  for (const policy of egress) {
    for (const rule of policy.spec?.egress ?? []) {
      const ports = rule.ports ?? [];
      if (ports.length === 0 || ports.some((port) => String(port.port) !== '53')) {
        problems.push(`${name}: NetworkPolicy ${policy.metadata?.name} allows egress beyond name resolution`);
      }
    }
  }

  const deployment = ofKind('Deployment').find((doc) => doc.metadata?.name === 'mimicway');
  const pod = deployment?.spec?.template?.spec;
  if (!pod) {
    problems.push(`${name}: no Deployment named mimicway`);
  } else {
    if (pod.automountServiceAccountToken !== 'false') {
      problems.push(`${name}: the pod mounts a service account token`);
    }
    if (pod.securityContext?.seccompProfile?.type !== 'RuntimeDefault') {
      problems.push(`${name}: the pod runs without the RuntimeDefault seccomp profile`);
    }
  }
  return problems;
}

/** The overlays of `k8sDir`: its directories with a kustomization.yaml, but base/. */
export function overlays(k8sDir) {
  return readdirSync(k8sDir, { withFileTypes: true })
    .filter((entry) => entry.isDirectory() && entry.name !== 'base')
    .filter((entry) => existsSync(path.join(k8sDir, entry.name, 'kustomization.yaml')))
    .map((entry) => entry.name)
    .sort();
}

const KEYCLOAK = {
  'auth.keycloak.url': 'https://keycloak.example.com',
  'auth.keycloak.realm': 'my-realm',
  'auth.keycloak.clientId': 'mimicway',
};
const OPENID = {
  'auth.openid.issuer': 'https://login.example.com',
  'auth.openid.clientId': 'mimicway',
  'auth.openid.redirectUri': 'https://mimicway.example.com/',
};
// What goes with each, and would be dropped without a word if the other were the way in.
const KEYCLOAK_OPTIONS = { 'auth.keycloak.issuer': 'https://login.example.com/realms/my-realm' };
const OPENID_OPTIONS = {
  'auth.openid.existingSecret': 'mimicway-openid',
  'auth.openid.caConfigMap': 'company-ca',
  'auth.openid.signInGroups[0]': 'testers',
  'auth.openid.adminGroups[0]': 'platform',
};

/**
 * Every way to give the required settings of the two sign-ins, or leave them out, with the words of its refusal: `null`
 * for the two that open one way in, and only one (decisions/0008-sign-in-through-any-openid-provider.md). Then each way
 * in with one option of the other.
 */
export function signInCases() {
  const subsets = (all) =>
    Object.entries(all).reduce((sets, entry) => [...sets, ...sets.map((set) => [...set, entry])], [[]]);
  const says = (openid, keycloak) => {
    if (openid.length > 0 && keycloak.length > 0) return 'keep one of the two ways to sign in';
    if (openid.length + keycloak.length === 0) return 'auth.openid or auth.keycloak is required';
    const all = Object.keys(openid.length > 0 ? OPENID : KEYCLOAK);
    const missing = all.find((name) => ![...openid, ...keycloak].some(([given]) => given === name));
    return missing ? `${missing} is required` : null;
  };
  const all = subsets(OPENID).flatMap((openid) =>
    subsets(KEYCLOAK).map((keycloak) => ({
      set: Object.fromEntries([...openid, ...keycloak]),
      says: says(openid, keycloak),
    })),
  );
  const mixed = (way, options) =>
    Object.entries(options).map(([name, value]) => ({
      set: { ...way, [name]: value },
      says: 'keep one of the two ways to sign in',
    }));
  return [...all, ...mixed(KEYCLOAK, OPENID_OPTIONS), ...mixed(OPENID, KEYCLOAK_OPTIONS)];
}

// What the chart may have that the base has not: the labels Helm wants and the pod is also selected by, the pod's
// restart when a setting changes, the claim kept when the release goes, the settings the base leaves to fill in, and
// the image it can name since it is published with it.
const CHART_ADDS = [
  'app.kubernetes.io/instance',
  'app.kubernetes.io/managed-by',
  'app.kubernetes.io/version',
  'helm.sh/chart',
  'helm.sh/resource-policy',
  'checksum/config',
  'KEYCLOAK_URL',
  'KEYCLOAK_REALM',
  'KEYCLOAK_CLIENT_ID',
  'OIDC_ISSUER',
  'OIDC_CLIENT_ID',
  'OIDC_REDIRECT_URI',
  'imagePullPolicy',
];

/** `value` without what CHART_ADDS names, nor the mappings that held nothing else, and with the image of the base. */
function asBase(value) {
  if (Array.isArray(value)) return value.map(asBase);
  if (value === null || typeof value !== 'object') return value;
  const kept = {};
  for (const [key, inner] of Object.entries(value)) {
    if (CHART_ADDS.includes(key)) continue;
    if (key === 'image') {
      kept.image = 'mimicway';
      continue;
    }
    const stripped = asBase(inner);
    if (key === 'annotations' && Object.keys(stripped).length === 0) continue;
    kept[key] = stripped;
  }
  return kept;
}

/** Where two values differ, each place with both of its values. */
function differences(chart, base, place) {
  const isMap = (value) => value !== null && typeof value === 'object';
  if (isMap(chart) && isMap(base) && Array.isArray(chart) === Array.isArray(base)) {
    const keys = [...new Set([...Object.keys(chart), ...Object.keys(base)])];
    return keys.flatMap((key) => differences(chart[key], base[key], `${place}.${key}`));
  }
  if (chart === base) return [];
  return [`${place}: ${JSON.stringify(chart)} in the chart, ${JSON.stringify(base)} in k8s/base`];
}

/** The problems of the chart rendered with its defaults, against the documents of k8s/base. */
export function compareWithBase(chart, base) {
  const byPlace = (documents) =>
    Object.fromEntries(documents.map((doc) => [`${doc.kind} ${doc.metadata?.name}`, asBase(doc)]));
  const [ours, theirs] = [byPlace(chart), byPlace(base)];
  const names = [...new Set([...Object.keys(ours), ...Object.keys(theirs)])];
  return names.flatMap((name) => differences(ours[name], theirs[name], `charts/mimicway: ${name}`));
}

/** The security of a pod as written: what no option of the chart may change. */
export function podSecurity(documents) {
  const pod = documents.find((doc) => doc.kind === 'Deployment')?.spec?.template?.spec;
  return {
    pod: pod?.securityContext,
    token: pod?.automountServiceAccountToken,
    containers: pod?.containers?.map((container) => container.securityContext),
  };
}

// Settings that would open Mimicway, or that would be dropped in silence: each is refused, with these words.
const REFUSED = [
  {
    set: { 'auth.enabled': 'false', 'ingress.enabled': 'true', 'ingress.host': 'a.example', 'ingress.tlsSecret': 't' },
    says: 'without authentication',
  },
  {
    set: { ...KEYCLOAK, 'ingress.enabled': 'true', 'ingress.host': 'a.example' },
    says: 'ingress.tlsSecret is required',
  },
  { set: { ...KEYCLOAK, 'ingress.enabled': 'true', 'ingress.tlsSecret': 't' }, says: 'ingress.host is required' },
  { set: { ...KEYCLOAK, 'config.AUTH_ENABLED': 'false' }, says: "'AUTH_ENABLED' not allowed" },
  // A secret written there would be read by whoever reads the ConfigMap.
  { set: { ...OPENID, 'config.OIDC_CLIENT_SECRET': 's' }, says: "'OIDC_CLIENT_SECRET' not allowed" },
  { set: { ...KEYCLOAK, 'config.MAX_CONFIG_BYTE': '3' }, says: "'MAX_CONFIG_BYTE' not allowed" },
  { set: { ...KEYCLOAK, 'auth.enabled': 'null' }, says: "missing property 'enabled'" },
  { set: { ...KEYCLOAK, 'service.port': 'null' }, says: "missing property 'port'" },
  { set: { ...KEYCLOAK, 'auth.enable': 'false' }, says: "'enable' not allowed" },
];

function helmTemplate(chartDir, args) {
  return execFileSync('helm', ['template', 'mimicway', chartDir, ...args], { encoding: 'utf8', stdio: 'pipe' });
}

const setting = (values) => Object.entries(values).flatMap(([key, value]) => ['--set', `${key}=${value}`]);

/** What `helm template` writes, read back from kustomize, which gives it the layout parseDocuments reads. */
function renderChart(chartDir, args) {
  const dir = mkdtempSync(path.join(tmpdir(), 'mimicway-chart-'));
  try {
    writeFileSync(path.join(dir, 'chart.yaml'), helmTemplate(chartDir, args));
    writeFileSync(path.join(dir, 'kustomization.yaml'), 'resources: [chart.yaml]\n');
    return parseDocuments(execFileSync('kubectl', ['kustomize', dir], { encoding: 'utf8' }));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

/** The version of Chart.yaml, `appVersion` included, against the one of Cargo.toml. */
export function checkVersions(chart, cargo) {
  const expected = /^version = "([^"]+)"/m.exec(cargo)?.[1];
  return ['version', 'appVersion'].flatMap((key) => {
    const found = new RegExp(`^${key}: "?([^"\\n]+)"?$`, 'm').exec(chart)?.[1];
    return found === expected ? [] : [`charts/mimicway/Chart.yaml: ${key} is ${found}, Cargo.toml says ${expected}`];
  });
}

/**
 * The settings `config` of the chart may name: those of the configuration table of README.md, but the ones the chart
 * writes itself (_helpers.tpl, or deployment.yaml for a secret).
 */
export function checkSettings(schema, templates, readme) {
  const listed = [...readme.matchAll(/^\| `([A-Z_]+)` \|/gm)].map(([, name]) => name);
  const written = [...templates.matchAll(/^(?: *- name: )?([A-Z_]+)(?:: |$)/gm)].map(([, name]) => name);
  const expected = listed.filter((name) => !written.includes(name));
  const found = Object.keys(schema.properties.config.properties);
  const problem = (what, names) =>
    names.length ? [`charts/mimicway/values.schema.json: config ${what} ${names}`] : [];
  return [
    ...problem(
      'lacks',
      expected.filter((name) => !found.includes(name)),
    ),
    ...problem(
      'should not have',
      found.filter((name) => !expected.includes(name)),
    ),
  ];
}

function checkChart(root) {
  const chartDir = path.join(root, 'charts', 'mimicway');
  const problems = checkVersions(
    readFileSync(path.join(chartDir, 'Chart.yaml'), 'utf8'),
    readFileSync(path.join(root, 'Cargo.toml'), 'utf8'),
  );
  problems.push(
    ...checkSettings(
      JSON.parse(readFileSync(path.join(chartDir, 'values.schema.json'), 'utf8')),
      ['_helpers.tpl', 'deployment.yaml']
        .map((name) => readFileSync(path.join(chartDir, 'templates', name), 'utf8'))
        .join('\n'),
      readFileSync(path.join(root, 'README.md'), 'utf8'),
    ),
  );
  const base = parseDocuments(
    execFileSync('kubectl', ['kustomize', path.join(root, 'k8s', 'base')], { encoding: 'utf8' }),
  );
  for (const signIn of [KEYCLOAK, OPENID]) {
    const byDefault = renderChart(chartDir, setting(signIn));
    problems.push(...checkOverlay('charts/mimicway', byDefault), ...compareWithBase(byDefault, base));
  }

  const everyOption = renderChart(chartDir, ['--values', path.join(root, 'scripts', 'chart-every-option.yaml')]);
  const wanted = JSON.stringify(podSecurity(base));
  const found = JSON.stringify(podSecurity(everyOption));
  if (found !== wanted)
    problems.push(`charts/mimicway: with every option, the pod's security is ${found}, not ${wanted}`);

  for (const { set, says } of [...REFUSED, ...signInCases()]) {
    const what = `charts/mimicway: ${JSON.stringify(set)}`;
    try {
      helmTemplate(chartDir, setting(set));
      if (says !== null) problems.push(`${what} is not refused`);
    } catch (error) {
      if (says === null) problems.push(`${what} is refused: ${error.stderr}`);
      else if (!String(error.stderr).includes(says))
        problems.push(`${what} is not refused with "${says}": ${error.stderr}`);
    }
  }
  return problems;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
  const k8sDir = path.join(root, 'k8s');
  const problems = checkChart(root);
  const names = overlays(k8sDir);
  for (const name of names) {
    const rendered = execFileSync('kubectl', ['kustomize', path.join(k8sDir, name)], { encoding: 'utf8' });
    problems.push(...checkOverlay(name, parseDocuments(rendered)));
  }
  if (problems.length > 0) {
    console.error(problems.join('\n'));
    process.exit(1);
  }
  console.log(`The ${names.length} overlays (${names.join(', ')}) and the Helm chart keep Mimicway closed by default.`);
}
