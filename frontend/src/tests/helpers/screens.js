// The screens the translation tests render, with the data and the clicks that open each of their states. The
// pseudo-locale test (l10n.test.js) proves on them that no visible word escapes t; the French test shows them in
// French. One list, so that both cover the same states of the interface.
import { fireEvent, waitFor } from '@testing-library/svelte';
import { expect } from 'vitest';

export const group = { name: 'g1', code: 'c0d3e', admins: ['u1'], members: ['u2'] };
export const proxied = {
  name: 'a1',
  listen_path: '/v1/{n}',
  real_target_url: 'http://10.0.0.1:8080',
  is_mocked: false,
  rewrite_directory_urls: false,
  group_name: 'g1',
  wsdl_mode: 'auto',
  rules: [],
};
export const fullRule = {
  name: 'r1',
  method: 'POST',
  sub_path: '/x1',
  action: 'mock',
  script: '2',
  state: { only_in: '1', go_to: '2', after: 2 },
  response_mode: 'advanced',
  conditions: {
    all_of: [{ source: { type: 'QueryParam', key: 'q' }, operator: { type: 'Eq', value: '1' } }],
    any_of: [{ source: { type: 'BodyRaw' }, operator: { type: 'Exists' } }],
  },
  response: {
    status: 200,
    headers: [{ name: 'Content-Type', value: 'application/json' }],
    body: [
      { type: 'Template', template: '{}' },
      { type: 'Literal', value: '1' },
      { type: 'Uuid' },
      { type: 'PickFrom', values: ['1', '2'] },
      { type: 'FakeData', kind: { type: 'FirstName' } },
      { type: 'PathSegment', index: 1 },
    ],
    chaos: { delay_ms: 1, delay_min_ms: null, delay_max_ms: null, error_rate: 0.1, error_status: 500 },
  },
};
export const mocked = { ...proxied, name: 'b2', is_mocked: true, group_name: null, rules: [fullRule] };
const collections = [{ path: '/c1/{id}', items: [{ id: 1 }] }];
const captured = {
  remaining_path: '/x1',
  path_params: {},
  query_params: { q: '1' },
  headers: {},
  body: '{}',
  body_truncated: true,
  content_type: null,
  state: '2',
};
const logs = [
  {
    timestamp: 1,
    service_name: 'b2',
    group_name: null,
    method: 'POST',
    path: '/b2/x1',
    mode: 'mock',
    rule_matched: 'r1',
    target_url: null,
    status: 200,
    captured,
  },
  {
    timestamp: 2,
    service_name: 'a1',
    group_name: 'g1',
    method: 'GET',
    path: '/c0d3e/a1/x2',
    mode: 'proxy',
    rule_matched: null,
    target_url: 'http://10.0.0.1:8080/x2',
    status: 502,
    captured: null,
  },
  {
    timestamp: 3,
    service_name: 'b2',
    group_name: null,
    method: 'GET',
    path: '/b2/x9',
    mode: 'no-rule',
    rule_matched: null,
    target_url: null,
    status: 404,
    captured: { ...captured, remaining_path: '/x9' },
  },
  ...['Listed', 'Read', 'Created', 'Replaced', 'Changed', 'Deleted', 'NotFound', 'Refused'].map((act, i) => ({
    timestamp: 4 + i,
    service_name: 'b2',
    group_name: null,
    method: 'GET',
    path: '/b2/c1',
    mode: 'collection',
    rule_matched: null,
    target_url: null,
    status: 200,
    captured: null,
    collection: { collection: '/c1/{id}', act, id: act === 'Listed' ? null : '7' },
  })),
];

const [asked, present] = [fullRule.conditions.all_of[0], fullRule.conditions.any_of[0]];
// Every verdict and every reason of the panel at once, though a request gives some of them only.
export const explanation = {
  rule: fullRule,
  outcome: 'failed',
  method_matches: false,
  sub_path_matches: false,
  all_of: [
    { condition: asked, verdict: 'matched', missing: null, found_value: '1', hint: null },
    { condition: asked, verdict: 'failed', missing: null, found_value: '2', hint: '1' },
    { condition: asked, verdict: 'failed', missing: null, found_value: null, hint: null },
    { condition: asked, verdict: 'unknown', missing: 'header_value', found_value: null, hint: null },
  ],
  any_of: [{ condition: present, verdict: 'unknown', missing: 'body', found_value: null, hint: null }],
};

const nothing = { settings: false, added: [], removed: [], changed: [], reordered: false };
const everything = { settings: true, added: ['r2'], removed: ['r3'], changed: ['r1'], reordered: true };
const compared = (name, state, over = {}) => ({ name, group_name: null, state, reason: null, ...nothing, ...over });
// A file with every verdict and every difference.
export const importProps = {
  file: {
    groups: [
      { name: 'g1', code: 'other' },
      { name: 'g2', code: 'c0d3e' },
    ],
    services: ['n1', 'b2', 'a1', 'x1'].map((name) => ({ ...mocked, name })),
  },
  comparison: {
    groups: [
      { name: 'g1', state: 'same', code: 'c0d3e', reason: null },
      { name: 'g2', state: 'new', code: 'c0d3f', reason: null },
    ],
    services: [
      compared('n1', 'new', { group_name: 'g2' }),
      compared('b2', 'different', everything),
      compared('a1', 'same'),
      compared('x1', 'refused', { reason: 'r1' }),
    ],
  },
  canReplaceAll: true,
};

/**
 * Gives the API client, mocked by the test file with `vi.mock('../lib/api.js')` (every function becomes a `vi.fn()`),
 * the answers the screens show.
 */
export function answerApi(api) {
  api.getAuthStatus.mockResolvedValue({ enabled: false, show_reset_button: true });
  api.getMessagingStatus.mockResolvedValue({ available: true });
  api.getTcpStatus.mockResolvedValue([
    { name: 't1', listen_port: 9000, address: '127.0.0.1:9000', listening: true, error: null },
  ]);
  api.getTcpServices.mockResolvedValue([
    { name: 't1', listen_port: 9000, rules: [{ name: 'r1', matcher: { type: 'Any' }, response_hex: '' }] },
  ]);
  api.readOpenApi.mockResolvedValue({
    service: { ...mocked, rules: mocked.rules.slice(0, 1) },
    skipped: [{ place: 'p1', reason: 'r1' }],
    skipped_more: 1,
  });
  // The demo service of the tutorial joins the two others once created.
  const created = [];
  api.getServices.mockImplementation(async () => [proxied, mocked, ...created]);
  api.getService.mockImplementation(async (name) => [mocked, ...created].find((s) => s.name === name));
  api.createService.mockImplementation(async (service) => {
    created.push(service);
    return service;
  });
  api.getGroups.mockResolvedValue([group]);
  api.getBackups.mockResolvedValue([{ filename: 'f1.yaml', created_at_ms: 1, size_bytes: 2048, protected: true }]);
  api.getAudit.mockResolvedValue({
    entries: [
      {
        seq: 2,
        at: '2027-01-02T10:00:00.000Z',
        who: { kind: 'user', name: 'u1' },
        via: 'PUT /api/services/s1',
        changes: [
          {
            kind: 'service',
            name: 's1',
            did: 'changed',
            was: { name: 's0' },
            diff: '@@ -1,1 +1,1 @@\n-a\n+b\n',
            cut: true,
          },
        ],
        more: 1,
        reordered: true,
        missed: 1,
      },
      { seq: 1, unreadable: true },
    ],
    before: 1,
    kept: true,
  });
  api.getLogs.mockResolvedValue(logs);
  api.getVersion.mockResolvedValue({ version: '1' });
  api.explainAnswer.mockResolvedValue({ explanation });
  api.getState.mockResolvedValue({ state: '2', known: ['1', '2'] });
  api.getCollections.mockResolvedValue([
    { path: '/c1/{id}', count: 1 },
    { path: '/c2/{id}', count: 2 },
  ]);
  api.getHits.mockImplementation(async (name) => ({ rules: name === 'b2' ? { r1: 3 } : {}, unmatched: 1 }));
  api.getMessagingLogs.mockResolvedValue([
    {
      timestamp: 1,
      direction: 'out',
      topic: 't1',
      service_name: 'b2',
      rule_matched: 'r1',
      matched: true,
      body_preview: '{}',
      body_truncated: true,
      body_size_bytes: 9,
    },
  ]);
  api.getObservationStatus.mockResolvedValue([{ group_name: 'g1', service_name: 'a1' }]);
  api.getRecording.mockResolvedValue({
    recording: true,
    calls: 24,
    requests: 22,
    changed: 1,
    ambiguous: 1,
    replaced: [
      'last_name',
      'first_name',
      'full_name',
      'email',
      'phone',
      'birth_date',
      'address',
      'street',
      'city',
      'postcode',
      'iban',
      'card',
      'national',
      'credential',
      null,
    ].map((kind, i) => ({ field: ['', '/', 'f'][i % 3], kind, values: 1 + (i % 2), chosen: !kind })),
    left_out: Object.fromEntries(
      [
        'not_text',
        'encoded',
        'partial',
        'too_large',
        'full',
        'interrupted',
        'no_answer',
        'method',
        'slash',
        'saving',
      ].map((r) => [r, 1]),
    ),
    rule_count: 22,
    rules: Array.from({ length: 21 }, (_, i) => ({
      method: 'GET',
      sub_path: '/x1',
      conditions: {
        all_of: i ? [{ source: { type: 'QueryParam', key: 'q' }, operator: { type: 'Eq', value: String(i) } }] : [],
        any_of: [],
      },
      status: 200,
      size: 2,
      calls: i + 1,
      redirected_to: i ? [] : [{ name: 'x5', group_name: 'g1' }],
    })),
    existing_rules: 1,
    covered_rules: 1,
  });
  api.getLinkedBackends.mockResolvedValue([
    {
      origin: 'http://10.0.0.2',
      addresses: ['http://10.0.0.2/x6'],
      routes: ['GET /x3/{hash}'],
      served_by: [{ name: 'x5', group_name: 'g1' }],
      draft: { name: 'backend-10-0-0-2', real_target_url: 'http://10.0.0.2', group_name: 'g1' },
    },
  ]);
  api.getServiceSuggestions.mockResolvedValue([
    {
      method: 'GET',
      sub_path: '/x2',
      paths: ['/x2'],
      path_count: 1,
      sample_count: 3,
      replaced: ['', '/', 'f'],
      merged: 1,
      outcome: 'Conditional',
      rules: [
        {
          method: 'GET',
          sub_path: '/x2',
          condition: { source: { type: 'QueryParam', key: 'q' }, operator: { type: 'Eq', value: '1' } },
          response: { status: 200, headers: [], body: [{ type: 'Literal', value: '1' }] },
          sample_count: 3,
        },
      ],
    },
    {
      method: 'GET',
      sub_path: '/x3/{hash}',
      paths: ['/x3/9f86d081'],
      path_count: 1,
      sample_count: 3,
      replaced: ['f'],
      merged: 2,
      outcome: 'Unconditional',
      rule: {
        method: 'GET',
        sub_path: '/x3/{hash}',
        condition: null,
        response: { status: 404, headers: [], body: [] },
        sample_count: 3,
        redirected_to: [{ name: 'x5', group_name: 'g1' }],
      },
    },
    {
      method: 'GET',
      sub_path: '/x4/{name}',
      paths: ['/x4/restA', '/x4/restB'],
      path_count: 2,
      sample_count: 3,
      outcome: 'Echo',
      rule: {
        method: 'GET',
        sub_path: '/x4/{name}',
        condition: null,
        echo: { type: 'PathParam', key: 'name' },
        response: { status: 200, headers: [], body: [{ type: 'Template', template: '{{path.name}}' }] },
        sample_count: 3,
      },
    },
    {
      method: 'GET',
      sub_path: '/x5',
      paths: ['/x5'],
      path_count: 1,
      sample_count: 4,
      outcome: 'VarianceUnexplained',
      response_class_count: 2,
    },
  ]);
  api.testRule.mockResolvedValue({
    overall_matched: false,
    method_matches: true,
    sub_path_matches: false,
    body_truncated: true,
    all_of: [{ condition: fullRule.conditions.all_of[0], matched: false, found_value: null, hint: null }],
    any_of: [{ condition: fullRule.conditions.any_of[0], matched: true, found_value: '1', hint: null }],
    // Both lists filled, although a real script lands in one of them only: each one's texts are checked on this screen.
    script_errors: [{ message: '1' }],
    script_results: [{ value: '1', fields: { k1: '2' } }],
  });
}

// Code, data marked translate="no" (names, URLs, template expressions) and form values are not interface text.
const NOT_INTERFACE_TEXT = 'code, pre, textarea, datalist, script, style, kbd, [translate="no"]';

/**
 * The interface text of `container`, as { text, where }: the own text of each element, then the title, placeholder,
 * aria-label and alt attributes. The text of an element comes as a whole, its code children standing for
 * placeholders, since a translated sentence may be split around them (see Sentence.svelte); its other children cut
 * it into pieces.
 */
export function visibleTexts(container) {
  const texts = [];
  for (const element of [container, ...container.querySelectorAll('*')]) {
    if (element.closest(NOT_INTERFACE_TEXT)) continue;
    // An option showing its own value is an identifier (an HTTP method, a fake-data kind).
    if (element.tagName === 'OPTION' && element.textContent.trim() === element.value) continue;
    const SEPARATOR = '\u0000';
    const own = [...element.childNodes]
      .map((n) => {
        if (n.nodeType === Node.TEXT_NODE) return n.textContent;
        if (n.nodeType !== Node.ELEMENT_NODE) return ''; // the comments Svelte uses as anchors
        return n.matches(NOT_INTERFACE_TEXT) ? ' ' : SEPARATOR;
      })
      .join('');
    for (const piece of own.split(SEPARATOR)) texts.push({ text: piece, where: `<${element.tagName.toLowerCase()}>` });
  }
  for (const element of container.querySelectorAll('[title], [placeholder], [aria-label], [alt]')) {
    if (element.closest('[translate="no"]')) continue;
    for (const attribute of ['title', 'placeholder', 'aria-label', 'alt']) {
      const value = element.getAttribute(attribute);
      if (value) texts.push({ text: value, where: `${attribute} of <${element.tagName.toLowerCase()}>` });
    }
  }
  return texts;
}

const click = (container, testId) => fireEvent.click(container.querySelector(`[data-testid="${testId}"]`));
const appeared = (container, testId) =>
  waitFor(() => expect(container.querySelector(`[data-testid="${testId}"]`)).not.toBeNull());

const component = (name) => async () => (await import(`../../lib/components/${name}.svelte`)).default;

const jsonFields = [
  { key: 'k1', fieldType: 'value', source: 'fake', value: 'FirstName', pipe: '', asNumber: false },
  {
    key: 'k2',
    fieldType: 'object',
    children: [{ key: 'k3', fieldType: 'value', source: 'path', value: 'n', pipe: '', asNumber: false }],
  },
  { key: 'k4', fieldType: 'array-values', items: [{ source: 'fixed', value: '1', asNumber: true }] },
  { key: 'k5', fieldType: 'array-objects', template: [] },
];
const xmlFields = [
  {
    tag: 'k1',
    nodeType: 'value',
    source: 'query',
    value: 'q',
    pipe: '',
    attributes: [{ name: 'k6', source: 'fixed', value: '1' }],
  },
  {
    tag: 'k2',
    nodeType: 'parent',
    children: [{ tag: 'k3', nodeType: 'value', source: 'fake', value: 'FirstName', pipe: '' }],
  },
];

async function pasteInvalidSample(container, prefix, sample) {
  await fireEvent.input(container.querySelector(`[data-testid="${prefix}-paste-builder-textarea"]`), {
    target: { value: sample },
  });
  await click(container, `${prefix}-paste-builder-analyze-button`);
  expect(container.querySelector(`[data-testid="${prefix}-paste-builder-error"]`)).not.toBeNull();
}

// The login screen, for people who type a password (`null`) or go to the page of this provider.
const loginForm = (provider) => async () => {
  (await import('../../lib/auth.svelte.js')).auth.provider = provider;
  return component('LoginForm')();
};

/**
 * The screens, in the groups the tests report: each has an `id`, loads its `component`, renders it with `props`, then
 * `open` clicks its way to the state to check.
 */
export const SCREEN_GROUPS = [
  {
    name: 'the application shell, its list and its dialogs',
    screens: [
      {
        id: 'app',
        component: async () => (await import('../../App.svelte')).default,
        open: async (c) => {
          await appeared(c, 'app-add-service-button');
          await click(c, 'service-group-header-g1');
          await click(c, 'service-group-header-ungrouped');
        },
      },
    ],
  },
  {
    name: 'the service screens',
    screens: [
      {
        id: 'api-importer',
        component: component('ApiImporter'),
        open: async (c) => {
          await fireEvent.input(c.querySelector('textarea'), { target: { value: 'openapi: 3.0.0' } });
          await fireEvent.submit(c.querySelector('form'));
          await appeared(c, 'api-importer-draft');
        },
      },
      {
        id: 'config-import',
        component: component('ConfigImport'),
        props: importProps,
        open: async (c) => {
          await click(c, 'config-import-replace-1');
        },
      },
      { id: 'service-form', component: component('ServiceForm'), props: { availableGroups: [group] } },
      {
        id: 'service-form-collections',
        component: component('ServiceForm'),
        props: { service: { ...mocked, collections }, isEdit: true },
      },
      {
        id: 'service-detail-proxied',
        component: component('ServiceDetail'),
        props: { service: proxied, availableGroups: [group] },
        open: async (c) => {
          await appeared(c, 'observation-refresh-suggestions-button-a1');
          await click(c, 'observation-refresh-suggestions-button-a1');
          await appeared(c, 'observation-suggestion-a1-0-0');
        },
      },
      {
        id: 'service-detail-mocked',
        component: component('ServiceDetail'),
        props: { service: { ...mocked, collections } },
      },
    ],
  },
  {
    name: 'the rule editor with every block open',
    screens: [
      {
        id: 'rule-form',
        component: component('RuleForm'),
        props: { rule: fullRule, serviceName: 'b2', listenPath: '/v1/{n}', existingRules: [] },
        open: async (c) => {
          await appeared(c, 'rule-tester-log-select');
          const select = c.querySelector('[data-testid="rule-tester-log-select"]');
          select.value = '0';
          await fireEvent.change(select);
          await click(c, 'rule-tester-test-button');
          await appeared(c, 'rule-tester-result');
          await click(c, 'rule-form-add-condition-allof-button');
        },
      },
    ],
  },
  {
    name: 'the response builders',
    screens: [
      { id: 'json-builder', component: component('JsonResponseBuilder'), props: { fields: jsonFields } },
      // Inside a nested field, the breadcrumb names the root.
      {
        id: 'json-builder-nested',
        component: component('JsonResponseBuilder'),
        props: { fields: jsonFields },
        open: (c) => click(c, 'json-builder-navigate-button-1'),
      },
      {
        id: 'json-builder-array-root',
        component: component('JsonResponseBuilder'),
        props: { fields: jsonFields, arrayRoot: true },
      },
      {
        id: 'json-paste',
        component: component('JsonPasteBuilder'),
        props: { fields: jsonFields.slice(0, 2), startParsed: true },
      },
      { id: 'xml-builder', component: component('XmlResponseBuilder'), props: { fields: xmlFields, rootTag: 'k0' } },
      {
        id: 'xml-paste',
        component: component('XmlPasteBuilder'),
        props: { fields: xmlFields, rootTag: 'k0', rootAttributes: [], startParsed: true },
      },
      {
        id: 'xml-paste-nested',
        component: component('XmlPasteBuilder'),
        props: { fields: xmlFields, rootTag: 'k0', rootAttributes: [], startParsed: true },
        open: (c) => click(c, 'xml-paste-builder-navigate-button-1'),
      },
    ],
  },
  {
    name: 'the errors of the by-example builders',
    screens: [
      {
        id: 'json-paste-error',
        component: component('JsonPasteBuilder'),
        open: (c) => pasteInvalidSample(c, 'json', '{oops'),
      },
      {
        id: 'xml-paste-error',
        component: component('XmlPasteBuilder'),
        open: (c) => pasteInvalidSample(c, 'xml', '<oops'),
      },
    ],
  },
  {
    name: 'the logs, groups, backups, TCP and sign-in screens',
    screens: [
      {
        id: 'request-log',
        component: component('RequestLog'),
        open: async (c) => {
          await appeared(c, 'request-log-detail-button-0');
          await click(c, 'request-log-detail-button-0');
        },
      },
      {
        id: 'request-log-why',
        component: component('RequestLog'),
        open: async (c) => {
          await appeared(c, 'request-log-detail-button-2');
          await click(c, 'request-log-detail-button-2');
          await click(c, 'request-log-why-button');
          await appeared(c, 'rule-verdict');
        },
      },
      {
        id: 'report-replay',
        component: component('ReportReplay'),
        open: async (c) => {
          const report = {
            mimicway_report: 1,
            rule: fullRule,
            request: { method: 'GET', path: '/1', remaining_path: '/1' },
          };
          await fireEvent.input(c.querySelector('[data-testid="report-replay-input"]'), {
            target: { value: JSON.stringify(report) },
          });
          await appeared(c, 'report-replay-verdict');
        },
      },
      {
        id: 'messaging-log',
        component: component('MessagingLog'),
        open: async (c) => {
          await appeared(c, 'messaging-log-detail-button-0');
          await click(c, 'messaging-log-detail-button-0');
        },
      },
      {
        id: 'group-manager',
        component: component('GroupManager'),
        props: { services: [proxied, mocked], authEnabled: true },
        open: async (c) => {
          await appeared(c, 'group-manager-manage-button-g1');
          await click(c, 'group-manager-manage-button-g1');
          await click(c, 'group-manager-new-group-button');
        },
      },
      {
        id: 'backup-manager',
        component: component('BackupManager'),
        open: (c) => appeared(c, 'backup-manager-item-f1.yaml'),
      },
      { id: 'audit-log', component: component('AuditLog'), open: (c) => appeared(c, 'audit-log-entry-1') },
      { id: 'tcp-manager', component: component('TcpServiceManager'), open: (c) => appeared(c, 'tcp-manager-item-t1') },
      {
        id: 'tcp-manager-new',
        component: component('TcpServiceManager'),
        open: async (c) => {
          await appeared(c, 'tcp-manager-add-button');
          await click(c, 'tcp-manager-add-button');
        },
      },
      {
        id: 'tutorial',
        component: component('TutorialPanel'),
        open: async (c) => {
          await click(c, 'tutorial-action-button');
          await appeared(c, 'tutorial-done');
          await click(c, 'tutorial-action-button');
          await appeared(c, 'tutorial-call');
        },
      },
      {
        id: 'tutorial-closing',
        component: component('TutorialPanel'),
        // It reopens where the screen before left it: at the call.
        open: async (c) => {
          await appeared(c, 'tutorial-call');
          await click(c, 'tutorial-close-button');
          await appeared(c, 'tutorial-question');
        },
      },
      {
        id: 'login-form',
        component: loginForm(null),
        // Submitted empty: the form says what is missing.
        open: async (c) => {
          await fireEvent.submit(c.querySelector('form'));
          await appeared(c, 'login-form-error');
        },
      },
      { id: 'login-provider', component: loginForm('10.0.0.1') },
      { id: 'login-signed-out', component: loginForm('10.0.0.1'), props: { signedOut: true } },
    ],
  },
];
