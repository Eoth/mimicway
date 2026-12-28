<script>
  // The "Mocked response" fieldset of a rule: format selector (JSON, XML, text, advanced template, events, file, empty), headers and
  // body, and also the script and the chaos settings. Those are fields of the rule rather than of its response, but the
  // form shows them in this fieldset.
  //
  // RuleForm.svelte keeps this component mounted whatever the rule's action: `visible` (true for a mock rule) only hides
  // the fieldset. Behind an {#if}, switching to proxy and back before saving would lose the headers, body, scripts and
  // chaos settings held here.
  //
  // RuleForm reads getPayload() and validate() through bind:this: getPayload() for every rule, validate() for a mock
  // rule only.
  import { tick, untrack } from 'svelte';
  import JsonResponseBuilder from './JsonResponseBuilder.svelte';
  import JsonPasteBuilder from './JsonPasteBuilder.svelte';
  import XmlResponseBuilder from './XmlResponseBuilder.svelte';
  import XmlPasteBuilder from './XmlPasteBuilder.svelte';
  import RuleScriptSlot from './RuleScriptSlot.svelte';
  import RuleEventsEditor from './RuleEventsEditor.svelte';
  import ToggleSwitch from './ToggleSwitch.svelte';
  import {
    fieldsToTemplate,
    templateToFields,
    templateToXmlFields,
    validateTemplateAsJson,
    validateTemplateAsXml,
    xmlFieldsToTemplate,
  } from '../tpl-utils.js';
  import { FAULTS, faultText } from '../faults.js';
  import { validateScript as apiValidateScript } from '../api.js';
  import { RHAI_FUNCTIONS } from '../rhai-functions.js';
  import Sentence from './Sentence.svelte';
  import { t, say, textOf, reasonOf, SaidError } from '../i18n.svelte.js';

  let { visible = true, initRule = null } = $props();

  const init = untrack(() => initRule);

  let status = $state(init?.response?.status ?? 200);
  let respHeaders = $state(init?.response?.headers ?? []);
  let fragments = $state(init?.response?.body ?? [{ type: 'Literal', value: '' }]);
  // Server-sent events: kept apart from the body, like the state of every other format, so that switching format and
  // back loses nothing; only the format shown at save time goes into the payload.
  let streamEvents = $state(init?.response?.events?.events ?? [{ event: null, data: '', delay_ms: 0 }]);
  let cutAt = $state(init?.response?.events?.cut_at ?? null);
  // The file it answers with ({ sha256, name }), kept apart in the same way.
  let file = $state.raw(init?.response?.file ?? null);
  let chaosEnabled = $state(!!init?.response?.chaos);
  let chaos = $state(
    init?.response?.chaos ?? { delay_ms: 0, delay_min_ms: null, delay_max_ms: null, error_rate: 0, error_status: 500 },
  );
  let limit = $state(untrack(() => ({ ...init?.response?.chaos?.limit })));
  // Both of them: a limit without its time is one of a minute.
  const limitSaid = () => (limit.calls ? { calls: limit.calls, seconds: limit.seconds || 60 } : null);

  // Whether the rate of the errors was written by the choice of a failure: it goes with it.
  let rateOfFault = false;
  function chooseFault(fault) {
    chaos.fault = fault || null;
    // Its field goes with the choice of a failure, and an empty one could not be saved.
    chaos.error_status ??= 500;
    // Chosen while no request fails, it would do nothing.
    if (fault && !chaos.error_rate) {
      chaos.error_rate = 1;
      rateOfFault = true;
    } else if (!fault && rateOfFault) {
      if (chaos.error_rate === 1) chaos.error_rate = 0;
      rateOfFault = false;
    }
  }

  let responseOpen = $state(true);

  const STRUCTURED_MODES = ['json-paste', 'json-guided', 'xml-paste', 'xml-guided'];

  // Reopening a rule shows the view that built it. The four structured views (json-paste, json-guided, xml-paste,
  // xml-guided) all save a single Template fragment, which tells neither them apart nor from a hand-written advanced
  // template: `Rule.response_mode` (src/models/mod.rs, read by the editor only) records the view. Without it (a rule
  // saved before that field existed), the view is guessed from the body's shape. A body that cannot be read back into
  // fields (invalid JSON or XML, a JSON array this editor did not write) opens on the advanced template instead of
  // failing.
  function computeInitialEditorState() {
    const body = init?.response?.body ?? [];
    const singleTemplate = body.length === 1 && body[0].type === 'Template' ? body[0].template : null;
    const singleLiteral = body.length === 1 && body[0].type === 'Literal' ? body[0].value : null;

    function fallbackMode() {
      if (!body.length) return 'json-paste';
      if (singleTemplate !== null) return 'advanced';
      if (singleLiteral !== null) return 'text';
      if (init?.response?.status === 204) return 'empty';
      return 'advanced';
    }

    // A rule with events, or a file, opens on them whatever its recorded view; such a recorded view without them (a
    // configuration edited by hand) opens on the body instead.
    const apart = ['events', 'file'];
    let mode = apart.find((one) => init?.response?.[one]) ?? init?.response_mode ?? fallbackMode();
    if (apart.includes(mode) && !init?.response?.[mode]) mode = fallbackMode();
    const structured = {};

    if (STRUCTURED_MODES.includes(mode)) {
      if (body.length === 0) {
        // An empty body (a new rule, or a rule whose response was never set) has nothing to restore: the view opens
        // empty. Treating it as a mismatch would open every new rule on the advanced template instead of JSON.
      } else if (singleTemplate === null) {
        // A body without the structured shape (configuration edited outside the UI): open the advanced template rather
        // than fail.
        mode = 'advanced';
      } else if (mode === 'json-paste' || mode === 'json-guided') {
        try {
          const r = readJsonTemplate(singleTemplate);
          structured.fields = r.fields;
          structured.arrayRoot = r.arrayRoot;
        } catch {
          mode = 'advanced';
        }
      } else if (mode === 'xml-paste' || mode === 'xml-guided') {
        try {
          const r = templateToXmlFields(singleTemplate);
          structured.fields = r.fields;
          structured.rootTag = r.rootTag;
          structured.rootAttributes = r.rootAttributes;
        } catch {
          mode = 'advanced';
        }
      }
    } else if (mode === 'text') {
      structured.textContent = singleLiteral ?? '';
    }

    return { mode, structured };
  }

  // A JSON template read back into fields. The by-example view saves an array sample as `[<item>]`, its item built by
  // fieldsToTemplate: without the brackets, the item must rebuild the template exactly, or the array is not one this
  // editor wrote (several items, hand-written text) and the error lets the caller keep the advanced template.
  function readJsonTemplate(tpl) {
    const text = tpl.trim();
    if (!text.startsWith('[')) return { fields: templateToFields(text), arrayRoot: false };
    try {
      const fields = templateToFields(text.slice(1, -1));
      if (`[${fieldsToTemplate(fields)}]` === text) return { fields, arrayRoot: true };
    } catch {
      /* reported below */
    }
    throw new SaidError(say('The JSON must be an object to be shown in the guided view.'));
  }

  const { mode: initialMode, structured: initialStructured } = computeInitialEditorState();

  let responseMode = $state(initialMode);

  // The by-example builders get `startParsed={jsonPasteFields.length > 0}` (or the XML one, in the markup below), never
  // a value derived from the mode: a new rule also starts in 'json-paste' or 'xml-paste' but has nothing to restore, so
  // it must show the paste area, not an empty list of fields. This holds after "Edit in detail" and back
  // (revealDetailMode, backToPasteMode), because Svelte mounts the builder again each time its {:else if} branch is
  // entered, and reads `startParsed` then.
  let jsonFields = $state(initialMode === 'json-guided' ? (initialStructured.fields ?? []) : []);
  let jsonPasteFields = $state(initialMode === 'json-paste' ? (initialStructured.fields ?? []) : []);
  // Both JSON views share the array root, and both XML views share the root tag and its attributes.
  let jsonArrayRoot = $state(initialStructured.arrayRoot ?? false);
  let xmlFields = $state(initialMode === 'xml-guided' ? (initialStructured.fields ?? []) : []);
  let xmlPasteFields = $state(initialMode === 'xml-paste' ? (initialStructured.fields ?? []) : []);
  let xmlRootTag = $state(initialStructured.rootTag ?? 'response');
  let xmlRootAttributes = $state(initialStructured.rootAttributes ?? []);
  let textContent = $state(initialStructured.textContent ?? '');

  // The template of a structured view, built from the state held here and never through the builders: they are
  // unmounted whenever the fieldset is folded or hidden (a proxy rule), or the other view of the format shows, and the
  // body must not depend on which one is mounted.
  function structuredTemplate(mode) {
    if (mode === 'json-paste' || mode === 'json-guided') {
      const object = fieldsToTemplate(mode === 'json-paste' ? jsonPasteFields : jsonFields);
      return jsonArrayRoot ? `[${object}]` : object;
    }
    return xmlFieldsToTemplate(mode === 'xml-paste' ? xmlPasteFields : xmlFields, xmlRootTag, xmlRootAttributes);
  }

  let scriptEnabled = $state(!!init?.script);
  let scriptCode = $state(init?.script ?? '');
  let scriptValidation = $state({ status: '', message: '' });

  async function validateScriptCode(code) {
    if (!code.trim()) {
      return { status: 'error', message: say('The script is empty.') };
    }
    try {
      const result = await apiValidateScript(code);
      return result.valid
        ? { status: 'ok', message: say('Valid script.') }
        : { status: 'error', message: result.error };
    } catch (e) {
      return { status: 'error', message: reasonOf(e) };
    }
  }

  async function handleValidateScript() {
    scriptValidation = { status: 'pending', message: say('Validating...') };
    scriptValidation = await validateScriptCode(scriptCode);
  }

  function buildFragmentsFromMode() {
    if (['empty', 'events', 'file'].includes(responseMode)) return [];
    if (STRUCTURED_MODES.includes(responseMode)) {
      return [{ type: 'Template', template: structuredTemplate(responseMode) }];
    }
    if (responseMode === 'text') {
      return [{ type: 'Literal', value: textContent }];
    }
    return fragments;
  }

  const fragmentTypes = $derived([
    ['Template', t('Template (expressions)')],
    ['Literal', t('Fixed text')],
    ['Uuid', t('UUID v4')],
    ['PickFrom', t('Random choice')],
    ['FakeData', t('Fake data')],
    ['PathSegment', t('URL segment (index)')],
  ]);
  const fakeKinds = $derived([
    ['FirstName', t('First name')],
    ['LastName', t('Last name')],
    ['Email', t('Email address')],
    ['PhoneNumber', t('Phone number')],
    ['PhoneNumberFR', t('Phone number (France)')],
    ['Integer', t('Integer')],
    ['CompanyName', t('Company name')],
    ['StreetName', t('Street name')],
    ['City', t('City')],
    ['CityFR', t('City (France)')],
    ['Postcode', t('Postcode')],
    ['PostcodeFR', t('Postcode (France)')],
    ['Siren', t('SIREN (French company number, 9 digits)')],
    ['Siret', t('SIRET (French establishment number, 14 digits)')],
    ['FullAddress', t('Full address')],
    ['FullAddressFR', t('Full address (France)')],
    ['DatePast', t('Past date')],
    ['DateFuture', t('Future date')],
    ['TimestampMs', t('Timestamp (ms)')],
    ['BoolRandom', t('Random boolean')],
    ['LoremSentence', t('Lorem ipsum sentence')],
    ['CountryFR', t('French-speaking country')],
    ['Iban', t('IBAN')],
    ['IbanFR', t('IBAN (France)')],
  ]);

  let pendingMode = $state(null);
  let modeKey = $state(0);
  let pendingConvMessage = $state('');
  let modeSelector = $state(null);
  let cancelButton = $state(null);
  let pasteBuilder = $state(null);
  const formats = $derived([
    ['json', t('JSON')],
    ['xml', t('XML')],
    ['text', t('Text')],
    ['advanced', t('Advanced template')],
    ['events', t('Event stream')],
    ['file', t('File')],
    ['empty', t('Empty (204)')],
  ]);
  const selectedFormat = $derived(formatOfMode(responseMode));
  const pendingLabel = $derived(formats.find(([value]) => value === formatOfMode(pendingMode))?.[1]);

  function moveFormat(event, index) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    selectFormat(formats[(index + step + formats.length) % formats.length][0]);
  }

  // The keyed block replaces the buttons. Focus the new selection, or the safe choice if conversion needs consent.
  async function restoreFormatFocus() {
    await tick();
    if (pendingMode) cancelButton?.focus();
    else modeSelector?.querySelector('[aria-checked="true"]')?.focus();
  }

  function requestModeSwitch(newMode) {
    if (newMode === responseMode) return;
    pendingMode = null;
    const draft = pasteBuilder?.hasDraft();
    if (!draft && !currentModeHasContent()) {
      applyModeSwitch(newMode);
      return;
    }
    const convResult = draft ? { ok: false } : tryConvert(responseMode, newMode);
    if (convResult.ok) {
      applyModeSwitch(newMode, convResult);
      return;
    }
    pendingMode = newMode;
    pendingConvMessage = convResult.reason || '';
    modeKey++;
  }

  function confirmModeSwitch() {
    if (pendingMode) {
      applyModeSwitch(pendingMode);
      pendingMode = null;
      pendingConvMessage = '';
      restoreFormatFocus();
    }
  }

  function cancelModeSwitch() {
    pendingMode = null;
    pendingConvMessage = '';
    modeKey++;
    restoreFormatFocus();
  }

  function applyModeSwitch(newMode, convResult) {
    if (convResult?.jsonFields) jsonFields = convResult.jsonFields;
    if (convResult?.jsonPasteFields) jsonPasteFields = convResult.jsonPasteFields;
    if (convResult?.jsonArrayRoot !== undefined) jsonArrayRoot = convResult.jsonArrayRoot;
    if (convResult?.xmlFields) xmlFields = convResult.xmlFields;
    if (convResult?.xmlPasteFields) xmlPasteFields = convResult.xmlPasteFields;
    if (convResult?.xmlRootTag !== undefined) xmlRootTag = convResult.xmlRootTag;
    if (convResult?.xmlRootAttributes !== undefined) xmlRootAttributes = convResult.xmlRootAttributes;
    if (convResult?.textContent !== undefined) textContent = convResult.textContent;
    if (convResult?.fragments) fragments = convResult.fragments;
    if (newMode === 'file') setContentType(typeOfFile);
    else if (responseMode === 'file') typeOfFile = setContentType(null);
    responseMode = newMode;
    modeKey++;
  }

  // The type of a file goes and comes back with it.
  let typeOfFile = null;
  function setContentType(type) {
    const isType = (h) => h.name.toLowerCase() === 'content-type';
    const before = respHeaders.find(isType)?.value ?? null;
    if (file)
      respHeaders = [
        ...(type ? [{ name: 'Content-Type', value: type }] : []),
        ...respHeaders.filter((h) => !isType(h)),
      ];
    return before;
  }

  // "Edit in detail": from the by-example view (json-paste, xml-paste) to the detailed one (json-guided, xml-guided),
  // with the same `fields` array, since both views share its shape. It bypasses the warning of
  // requestModeSwitch/tryConvert: it shows more controls over the same data rather than converting it.
  function revealDetailMode() {
    if (responseMode === 'json-paste') {
      jsonFields = jsonPasteFields;
      responseMode = 'json-guided';
    } else if (responseMode === 'xml-paste') {
      xmlFields = xmlPasteFields;
      responseMode = 'xml-guided';
    }
  }

  // The way back, mirror of revealDetailMode(): the same fields, copied without a warning. The by-example builder is
  // mounted again (Svelte changes {:else if} branch) and reads `startParsed={jsonPasteFields.length > 0}` then, so it
  // shows the fields rather than an empty paste area.
  function backToPasteMode() {
    if (responseMode === 'json-guided') {
      jsonPasteFields = jsonFields;
      responseMode = 'json-paste';
    } else if (responseMode === 'xml-guided') {
      xmlPasteFields = xmlFields;
      responseMode = 'xml-paste';
    }
  }

  // The four structured modes make two format buttons (JSON, XML); text, advanced, events and empty are one mode each.
  function formatOfMode(mode) {
    if (mode === 'json-paste' || mode === 'json-guided') return 'json';
    if (mode === 'xml-paste' || mode === 'xml-guided') return 'xml';
    return mode;
  }

  function selectFormat(fmt) {
    // Already this format (by example or in detail): a second click on its button must not reset the structure being
    // built.
    if (selectedFormat === fmt) {
      if (pendingMode) cancelModeSwitch();
      return;
    }
    const target = fmt === 'json' ? 'json-paste' : fmt === 'xml' ? 'xml-paste' : fmt;
    requestModeSwitch(target);
    restoreFormatFocus();
  }

  function currentModeHasContent() {
    if (responseMode === 'json-paste') return jsonPasteFields.length > 0;
    if (responseMode === 'json-guided') return jsonFields.length > 0;
    if (responseMode === 'xml-guided') return xmlFields.length > 0;
    if (responseMode === 'xml-paste') return xmlPasteFields.length > 0;
    if (responseMode === 'text') return textContent.trim().length > 0;
    if (responseMode === 'events') return streamEvents.some((e) => e.data?.trim() || e.event);
    if (responseMode === 'file') return !!file;
    if (responseMode === 'advanced')
      return fragments.some((f) => {
        if (f.type === 'Template') return f.template?.trim();
        if (f.type === 'Literal') return f.value?.trim();
        return true;
      });
    return false;
  }

  function getAdvancedTemplate() {
    return fragments
      .map((f) => {
        if (f.type === 'Literal') return f.value ?? '';
        if (f.type === 'Template') return f.template ?? '';
        return '';
      })
      .join('');
  }

  function tryConvert(from, to) {
    if (from === 'advanced' && to === 'text') {
      return { ok: true, textContent: getAdvancedTemplate() };
    }
    if (from === 'text' && to === 'advanced') {
      return { ok: true, fragments: [{ type: 'Literal', value: textContent }] };
    }
    if (from === 'advanced' && to === 'json-guided') {
      return tryAdvancedToJsonGuided();
    }
    if (from === 'advanced' && to === 'json-paste') {
      // The JSON button opens 'json-paste' (selectFormat): the same conversion as towards 'json-guided', stored in
      // jsonPasteFields.
      const r = tryAdvancedToJsonGuided();
      return r.ok ? { ok: true, jsonPasteFields: r.jsonFields, jsonArrayRoot: r.jsonArrayRoot } : r;
    }
    if (from === 'advanced' && to === 'xml-guided') {
      return tryAdvancedToXmlGuided();
    }
    if (from === 'advanced' && to === 'xml-paste') {
      const r = tryAdvancedToXmlGuided();
      return r.ok
        ? {
            ok: true,
            xmlPasteFields: r.xmlFields ?? [],
            xmlRootTag: r.xmlRootTag,
            xmlRootAttributes: r.xmlRootAttributes,
          }
        : r;
    }
    // Every structured view, by example or in detail, turns into its own template: nothing is lost.
    if (STRUCTURED_MODES.includes(from) && to === 'advanced') {
      return { ok: true, fragments: [{ type: 'Template', template: structuredTemplate(from) }] };
    }
    if (from === 'json-guided' && to === 'xml-guided') {
      return tryJsonFieldsToXmlFields(jsonFields);
    }
    if (from === 'json-guided' && to === 'xml-paste') {
      const r = tryJsonFieldsToXmlFields(jsonFields);
      return r.ok ? { ok: true, xmlPasteFields: r.xmlFields ?? [] } : r;
    }
    if (from === 'json-paste' && to === 'xml-paste') {
      // The same conversion, from jsonPasteFields (same shape as jsonFields).
      const r = tryJsonFieldsToXmlFields(jsonPasteFields);
      return r.ok ? { ok: true, xmlPasteFields: r.xmlFields ?? [] } : r;
    }
    if (from === 'xml-guided' && to === 'json-guided') {
      return {
        ok: false,
        reason: say('Converting XML to guided JSON is not supported. Go through the advanced template mode.'),
      };
    }
    if ((from === 'xml-guided' || from === 'xml-paste') && to === 'json-paste') {
      return {
        ok: false,
        reason: say('Converting XML to JSON is not supported. Go through the advanced template mode.'),
      };
    }
    return { ok: false };
  }

  function tryAdvancedToJsonGuided() {
    const tpl = getAdvancedTemplate();
    if (!tpl.trim()) return { ok: true, jsonFields: [], jsonArrayRoot: false };
    const jsonErr = validateTemplateAsJson(tpl);
    if (jsonErr) {
      return {
        ok: false,
        reason: say(
          'Cannot convert: {0}. Check the braces: { and } are literal, {{ and }} enclose a variable.',
          jsonErr,
        ),
      };
    }
    try {
      const r = readJsonTemplate(tpl);
      return { ok: true, jsonFields: r.fields, jsonArrayRoot: r.arrayRoot };
    } catch (e) {
      return { ok: false, reason: say('Cannot convert: {0}', reasonOf(e)) };
    }
  }

  // Succeeds for any well-formed XML template, like tryAdvancedToJsonGuided above: templateToXmlFields, which also
  // restores the view when a rule is reopened, reads the `{{expr | pipe}}` template back into fields, root tag and root
  // attributes included.
  function tryAdvancedToXmlGuided() {
    const tpl = getAdvancedTemplate();
    if (!tpl.trim()) return { ok: true, xmlFields: [] };
    const xmlErr = validateTemplateAsXml(tpl);
    if (xmlErr) {
      return { ok: false, reason: say('Cannot convert: {0}', xmlErr) };
    }
    try {
      const parsed = templateToXmlFields(tpl);
      return {
        ok: true,
        xmlFields: parsed.fields,
        xmlRootTag: parsed.rootTag,
        xmlRootAttributes: parsed.rootAttributes,
      };
    } catch (e) {
      return { ok: false, reason: say('Cannot convert: {0}', reasonOf(e)) };
    }
  }

  // Takes either array of JSON fields, jsonFields (in detail) or jsonPasteFields (by example): they have the same shape.
  function tryJsonFieldsToXmlFields(sourceFields) {
    if (!sourceFields.length) return { ok: true, xmlFields: [] };
    try {
      const xmlF = sourceFields.filter((f) => f.key?.trim()).map((f) => jsonFieldToXmlNode(f));
      return { ok: true, xmlFields: xmlF };
    } catch {
      return {
        ok: false,
        reason: say('The JSON structure holds elements XML cannot express (arrays of scalar values).'),
      };
    }
  }

  function jsonFieldToXmlNode(f) {
    const ft = f.fieldType || 'value';
    if (ft === 'object') {
      return {
        tag: f.key,
        nodeType: 'parent',
        children: (f.children || []).filter((c) => c.key?.trim()).map((c) => jsonFieldToXmlNode(c)),
      };
    }
    if (ft === 'array-objects') {
      return {
        tag: f.key,
        nodeType: 'parent',
        children: (f.template || []).filter((c) => c.key?.trim()).map((c) => jsonFieldToXmlNode(c)),
      };
    }
    if (ft === 'array-values') {
      throw new Error('incompatible');
    }
    return { tag: f.key, nodeType: 'value', source: f.source || 'fixed', value: f.value || '', pipe: f.pipe || '' };
  }

  function addFragment() {
    fragments = [...fragments, { type: 'Literal', value: '' }];
  }
  function removeFragment(idx) {
    fragments = fragments.filter((_, i) => i !== idx);
  }
  function moveFragment(idx, dir) {
    const t = idx + dir;
    if (t < 0 || t >= fragments.length) return;
    const c = [...fragments];
    [c[idx], c[t]] = [c[t], c[idx]];
    fragments = c;
  }
  function updateFragmentType(idx, newType) {
    const c = [...fragments];
    if (newType === 'Literal') c[idx] = { type: 'Literal', value: '' };
    else if (newType === 'Uuid') c[idx] = { type: 'Uuid' };
    else if (newType === 'PickFrom') c[idx] = { type: 'PickFrom', values: [''] };
    else if (newType === 'FakeData') c[idx] = { type: 'FakeData', kind: { type: 'FirstName' } };
    else if (newType === 'PathSegment') c[idx] = { type: 'PathSegment', index: 0 };
    else if (newType === 'Template') c[idx] = { type: 'Template', template: '' };
    fragments = c;
  }
  function updateFakeKind(idx, kindType) {
    const c = [...fragments];
    const kind = kindType === 'Integer' ? { type: 'Integer', min: 0, max: 100 } : { type: kindType };
    c[idx] = { ...c[idx], kind };
    fragments = c;
  }
  // An empty field is no seed, never the seed of an empty text: a new value at each answer.
  function updateFakeSeed(idx, seed) {
    const c = [...fragments];
    c[idx] = { type: 'FakeData', kind: c[idx].kind, ...(seed && { seed }) };
    fragments = c;
  }
  function addPickValue(idx) {
    const c = [...fragments];
    c[idx] = { ...c[idx], values: [...c[idx].values, ''] };
    fragments = c;
  }
  function removePickValue(fi, vi) {
    const c = [...fragments];
    c[fi] = { ...c[fi], values: c[fi].values.filter((_, i) => i !== vi) };
    fragments = c;
  }

  const commonHeaders = [
    'Content-Type',
    'Accept',
    'Authorization',
    'Cache-Control',
    'X-Request-Id',
    'X-Correlation-Id',
    'X-Forwarded-For',
    'Access-Control-Allow-Origin',
    'Access-Control-Allow-Methods',
  ];

  const commonContentTypes = [
    'application/json',
    'application/xml',
    'text/plain',
    'text/html',
    'application/x-www-form-urlencoded',
    'multipart/form-data',
    'application/octet-stream',
    'application/pdf',
  ];

  function addHeader() {
    respHeaders = [...respHeaders, { name: '', value: '' }];
  }
  function removeHeader(idx) {
    respHeaders = respHeaders.filter((_, i) => i !== idx);
  }

  function chooseFile(chosen, type) {
    file = chosen;
    setContentType(type);
  }

  export function validate() {
    if (responseMode === 'file' && !file) return say('Choose the file the rule answers with.');
    if (responseMode === 'events' && streamEvents.length === 0) {
      return say('An event stream needs at least one event.');
    }
    if (responseMode === 'json-paste') {
      const err = validateTemplateAsJson(structuredTemplate(responseMode));
      if (err) return say('Invalid example JSON: {0}', err);
    }
    if (responseMode === 'json-guided') {
      const err = validateTemplateAsJson(structuredTemplate(responseMode));
      if (err) return say('Invalid guided JSON: {0}', err);
    }
    if (responseMode === 'xml-paste' || responseMode === 'xml-guided') {
      const err = validateTemplateAsXml(structuredTemplate(responseMode));
      if (err) return err;
    }
    if (responseMode === 'advanced') {
      const tpl = getAdvancedTemplate();
      const ct = respHeaders.find((h) => h.name?.toLowerCase() === 'content-type')?.value?.toLowerCase() || '';
      if (ct.includes('json') && tpl.trim()) {
        const err = validateTemplateAsJson(tpl);
        if (err) return say('JSON Content-Type but invalid template: {0}', err);
      }
      if (ct.includes('xml') && tpl.trim()) {
        const xmlErr = validateTemplateAsXml(tpl);
        if (xmlErr) return say('XML Content-Type but invalid template: {0}', xmlErr);
      }
    }
    return null;
  }

  export function getPayload() {
    const finalStatus = responseMode === 'empty' ? 204 : status;
    const finalHeaders = responseMode === 'empty' ? [] : respHeaders.filter((h) => h.name.trim());
    if (
      (responseMode === 'json-guided' || responseMode === 'json-paste') &&
      !finalHeaders.some((h) => h.name.toLowerCase() === 'content-type')
    ) {
      finalHeaders.push({ name: 'Content-Type', value: 'application/json' });
    }
    if (
      (responseMode === 'xml-guided' || responseMode === 'xml-paste') &&
      !finalHeaders.some((h) => h.name.toLowerCase() === 'content-type')
    ) {
      finalHeaders.push({ name: 'Content-Type', value: 'application/xml' });
    }
    const finalBody = buildFragmentsFromMode();
    return {
      response: {
        status: finalStatus,
        headers: finalHeaders,
        body: finalBody,
        chaos: chaosEnabled ? { ...chaos, limit: limitSaid() ?? undefined } : null,
        events: responseMode === 'events' ? { events: streamEvents, cut_at: cutAt } : null,
        file: responseMode === 'file' ? file : null,
      },
      script: scriptEnabled && scriptCode.trim() ? scriptCode.trim() : null,
      // Records the view, to reopen it next time. The values of `responseMode` are the kebab-case variants of
      // ResponseEditorMode (src/models/mod.rs), so no mapping is needed.
      response_mode: responseMode,
    };
  }
</script>

{#snippet mainScriptHelp()}
  <p class="field-hint">
    <strong>{t('Available context:')}</strong>
    <Sentence
      text={t('{0} (text), {1}, {2}, {3} (key/value maps)')}
      codes={['request.body', 'request.headers', 'request.query', 'request.path']}
    />
  </p>
  <p class="field-hint">
    <strong>{t('Result:')}</strong>
    <Sentence
      text={t('The last expression is returned. A string → {0}. An object {1} → {2}')}
      codes={['{{script}}', '#{key: val}', '{{script.key}}']}
    />
  </p>
  <details class="script-examples">
    <summary class="field-hint">{t('Rhai examples and syntax')}</summary>
    <div class="script-examples-content">
      <p><strong>{t('Variables:')}</strong> <code>let x = 42;</code> <code>let s = "hello";</code></p>
      <p><strong>{t('Conditions:')}</strong> <code>if x &gt; 10 {'{'} "big" {'}'} else {'{'} "small" {'}'}</code></p>
      <p>
        <strong>{t('Strings:')}</strong> <code>s.to_upper()</code> <code>s.len()</code> <code>s.contains("el")</code>
        <code>s.replace("a", "b")</code>
      </p>
      <p>
        <strong>{t('Available functions and context data')}</strong>
        {t('(autocompletion in the editor: type the start of a name, or Ctrl+Space):')}
      </p>
      <ul class="script-fn-list">
        {#each RHAI_FUNCTIONS as fn}
          <li><code>{fn.signature}</code> — {fn.description}</li>
        {/each}
      </ul>
      <p>
        <strong>{t('Returned object:')}</strong> <code>#{'{'} key: "val", n: random_int(1,100) {'}'}</code>
        <Sentence text={t('available as {0}')} codes={['{{script.key}}']} />
      </p>
      <p>
        <strong>{t('4 in 5 ratio:')}</strong>
        <code>
          if random_int(1,5) &lt;= 4 {'{'} #{'{'} status: "ok" {'}'}
          {'}'} else {'{'} #{'{'} status: "ko" {'}'}
          {'}'}
        </code>
      </p>
      <p>
        <strong>{t('Same value for the same id:')}</strong>
        <code>seeded_pick(request.path.id, ["Acme Ltd", "Globex Corp"])</code>
      </p>
      <p class="field-hint">
        {t('Sandbox: no file or network access, 10,000 operations at most.')}
        <a href="https://rhai.rs/book/" target="_blank" rel="noopener">{t('Rhai documentation')}</a>
      </p>
    </div>
  </details>
{/snippet}

{#if visible}
  <fieldset class="section section-response">
    <legend>
      <button
        type="button"
        class="legend-toggle"
        onclick={() => (responseOpen = !responseOpen)}
        aria-expanded={responseOpen}
        data-testid="rule-form-response-toggle-button"
      >
        {responseOpen ? '▼' : '▶'}
        {t('Mocked response')}
      </button>
    </legend>

    <div hidden={!responseOpen}>
      {#key modeKey}
        <!--
      One button per format. JSON and XML each have two views, by example and in detail: the "Edit in detail" button
      below switches between them (revealDetailMode), so the selector stays a single row.
    -->
        <div bind:this={modeSelector} class="mode-selector" role="radiogroup" aria-label={t('Response format')}>
          {#each formats as [val, label], index}
            <button
              type="button"
              class="mode-btn"
              tabindex={selectedFormat === val ? 0 : -1}
              onkeydown={(event) => moveFormat(event, index)}
              onclick={() => selectFormat(val)}
              role="radio"
              aria-checked={selectedFormat === val}
              data-testid="rule-form-mode-button-{val}"
            >
              {label}
            </button>
          {/each}
        </div>
      {/key}

      {#if pendingMode}
        <div class="callout callout-warning" role="alert">
          <p id="format-warning">
            {textOf(pendingConvMessage) || t('Switching to the "{0}" mode may lose data.', pendingLabel)}
          </p>
          <div class="callout-actions">
            <button
              type="button"
              class="btn btn-sm btn-secondary"
              aria-describedby="format-warning"
              bind:this={cancelButton}
              onclick={cancelModeSwitch}
              data-testid="rule-form-mode-switch-cancel-button"
            >
              {t('Cancel')}
            </button>
            <button
              type="button"
              class="btn btn-sm btn-primary"
              onclick={confirmModeSwitch}
              data-testid="rule-form-mode-switch-confirm-button"
            >
              {t('Switch anyway')}
            </button>
          </div>
        </div>
      {/if}

      {#if responseMode !== 'empty'}
        <div class="response-metadata">
          <div class="form-field">
            <label for="resp-status">{t('HTTP status')}</label>
            <input
              id="resp-status"
              type="number"
              bind:value={status}
              min="100"
              max="599"
              data-testid="rule-form-status-input"
            />
          </div>
          <div class="response-headers">
            <strong>{t('Headers')}</strong>
            {#each respHeaders as hdr, idx}
              <div class="header-row">
                <input
                  type="text"
                  bind:value={hdr.name}
                  placeholder="Content-Type"
                  aria-label={t('Name of the header {0}', idx + 1)}
                  list="dl-header-names"
                  autocomplete="off"
                  data-testid="rule-form-header-name-input-{idx}"
                />
                <input
                  type="text"
                  bind:value={hdr.value}
                  placeholder="application/json"
                  aria-label={t('Value of the header {0}', idx + 1)}
                  list={hdr.name?.toLowerCase() === 'content-type' ? 'dl-content-types' : undefined}
                  autocomplete="off"
                  data-testid="rule-form-header-value-input-{idx}"
                />
                <button
                  type="button"
                  class="btn-icon btn-icon-s btn-delete"
                  onclick={() => removeHeader(idx)}
                  aria-label={t('Delete the header')}
                  data-testid="rule-form-remove-header-button-{idx}"
                >
                  &#10005;
                </button>
              </div>
            {/each}
            <datalist id="dl-header-names">
              {#each commonHeaders as h}<option value={h}></option>{/each}
            </datalist>
            <datalist id="dl-content-types">
              {#each commonContentTypes as ct}<option value={ct}></option>{/each}
            </datalist>
            <button
              type="button"
              class="btn btn-sm btn-outline"
              onclick={addHeader}
              data-testid="rule-form-add-header-button"
            >
              {t('+ Header')}
            </button>
            {#if responseMode === 'json-guided' || responseMode === 'json-paste'}
              <span class="field-hint">{t('Content-Type: application/json is added automatically.')}</span>
            {:else if responseMode === 'events'}
              <span class="field-hint">{t('Content-Type: text/event-stream is added automatically.')}</span>
            {/if}
          </div>
        </div>
      {/if}

      {#if responseMode === 'json-paste'}
        <div class="sub-section">
          <JsonPasteBuilder
            bind:this={pasteBuilder}
            fields={jsonPasteFields}
            startParsed={jsonPasteFields.length > 0}
            arrayRoot={jsonArrayRoot}
            onUpdate={(f) => (jsonPasteFields = f)}
            onArrayRootChange={(v) => (jsonArrayRoot = v)}
          />
          <button
            type="button"
            class="btn btn-sm btn-outline open-detail-button"
            onclick={revealDetailMode}
            data-testid="rule-form-open-detail-button"
          >
            {t('Edit in detail (full structure) →')}
          </button>
        </div>
      {:else if responseMode === 'json-guided'}
        <div class="sub-section">
          <JsonResponseBuilder fields={jsonFields} arrayRoot={jsonArrayRoot} onUpdate={(f) => (jsonFields = f)} />
          <button
            type="button"
            class="btn btn-sm btn-outline back-to-paste-button"
            onclick={backToPasteMode}
            data-testid="rule-form-back-to-paste-button"
          >
            {t('← Back to the “by example” view')}
          </button>
        </div>
      {:else if responseMode === 'xml-paste'}
        <div class="sub-section">
          <XmlPasteBuilder
            bind:this={pasteBuilder}
            fields={xmlPasteFields}
            rootTag={xmlRootTag}
            rootAttributes={xmlRootAttributes}
            startParsed={xmlPasteFields.length > 0}
            onUpdate={(f) => (xmlPasteFields = f)}
            onRootChange={(root) => {
              xmlRootTag = root.rootTag;
              xmlRootAttributes = root.rootAttributes;
            }}
          />
          <button
            type="button"
            class="btn btn-sm btn-outline open-detail-button"
            onclick={revealDetailMode}
            data-testid="rule-form-open-detail-button"
          >
            {t('Edit in detail (full structure) →')}
          </button>
        </div>
      {:else if responseMode === 'xml-guided'}
        <div class="sub-section">
          <XmlResponseBuilder
            fields={xmlFields}
            rootTag={xmlRootTag}
            rootAttributes={xmlRootAttributes}
            onUpdate={(f) => (xmlFields = f)}
            onRootTagChange={(tag) => (xmlRootTag = tag)}
          />
          <button
            type="button"
            class="btn btn-sm btn-outline back-to-paste-button"
            onclick={backToPasteMode}
            data-testid="rule-form-back-to-paste-button"
          >
            {t('← Back to the “by example” view')}
          </button>
        </div>
      {:else if responseMode === 'text'}
        <div class="sub-section">
          <strong>{t('Text content')}</strong>
          <textarea
            bind:value={textContent}
            rows="5"
            placeholder={t('Response content as plain text')}
            aria-label={t('Text content of the response')}
            class="text-area"
            data-testid="rule-form-text-content-textarea"></textarea>
        </div>
      {:else if responseMode === 'advanced'}
        <div class="sub-section">
          <strong>{t('Response body (fragments)')}</strong>
          <p class="section-help">{t('Build the response from blocks joined in order.')}</p>

          {#each fragments as frag, idx}
            <div class="fragment-card" data-testid="rule-form-fragment-card-{idx}">
              <div class="fragment-header">
                <span class="frag-index">{idx + 1}</span>
                <select
                  value={frag.type}
                  onchange={(e) => updateFragmentType(idx, e.target.value)}
                  aria-label={t('Type of the fragment {0}', idx + 1)}
                  data-testid="rule-form-fragment-type-select-{idx}"
                >
                  {#each fragmentTypes as [value, label]}
                    <option {value}>{label}</option>
                  {/each}
                </select>
                <div class="fragment-actions">
                  <button
                    type="button"
                    class="btn-icon btn-icon-s"
                    onclick={() => moveFragment(idx, -1)}
                    disabled={idx === 0}
                    aria-label={t('Move up')}
                    title={t('Move up')}
                    data-testid="rule-form-fragment-moveup-button-{idx}"
                  >
                    &#9650;
                  </button>
                  <button
                    type="button"
                    class="btn-icon btn-icon-s"
                    onclick={() => moveFragment(idx, 1)}
                    disabled={idx === fragments.length - 1}
                    aria-label={t('Move down')}
                    title={t('Move down')}
                    data-testid="rule-form-fragment-movedown-button-{idx}"
                  >
                    &#9660;
                  </button>
                  <button
                    type="button"
                    class="btn-icon btn-icon-s btn-delete"
                    onclick={() => removeFragment(idx)}
                    aria-label={t('Delete')}
                    title={t('Delete')}
                    data-testid="rule-form-fragment-delete-button-{idx}"
                  >
                    &#10005;
                  </button>
                </div>
              </div>
              <div class="fragment-body">
                {#if frag.type === 'Literal'}
                  <textarea
                    bind:value={frag.value}
                    rows="2"
                    placeholder={t('e.g. {0}', '{"id":"')}
                    aria-label={t('Text content')}
                    data-testid="rule-form-fragment-literal-textarea-{idx}"></textarea>
                {:else if frag.type === 'Uuid'}
                  <p class="frag-info">{t('A UUID v4 generated for each request.')}</p>
                {:else if frag.type === 'PickFrom'}
                  {#each frag.values as val, vi}
                    <div class="pick-row">
                      <input
                        type="text"
                        bind:value={frag.values[vi]}
                        placeholder={t('Value {0}', vi + 1)}
                        aria-label={t('Value {0}', vi + 1)}
                        data-testid="rule-form-fragment-pick-input-{idx}-{vi}"
                      />
                      <button
                        type="button"
                        class="btn-icon btn-icon-s btn-delete"
                        onclick={() => removePickValue(idx, vi)}
                        aria-label={t('Delete')}
                        data-testid="rule-form-fragment-pick-remove-button-{idx}-{vi}"
                      >
                        &#10005;
                      </button>
                    </div>
                  {/each}
                  <button
                    type="button"
                    class="btn btn-sm btn-outline"
                    onclick={() => addPickValue(idx)}
                    data-testid="rule-form-fragment-pick-add-button-{idx}"
                  >
                    {t('+ Value')}
                  </button>
                {:else if frag.type === 'FakeData'}
                  <select
                    value={frag.kind?.type ?? 'FirstName'}
                    onchange={(e) => updateFakeKind(idx, e.target.value)}
                    aria-label={t('Kind of fake data')}
                    data-testid="rule-form-fragment-fake-select-{idx}"
                  >
                    {#each fakeKinds as [value, label]}<option {value}>{label}</option>{/each}
                  </select>
                  <input
                    type="text"
                    value={frag.seed ?? ''}
                    oninput={(e) => updateFakeSeed(idx, e.target.value)}
                    aria-label={t('Seed: the same one always gives the same value')}
                    placeholder={t('Seed (optional)')}
                    title={t('Seed: the same one always gives the same value')}
                    data-testid="rule-form-fragment-fake-seed-{idx}"
                  />
                {:else if frag.type === 'PathSegment'}
                  <label class="inline-label">
                    {t('Position')}
                    <input
                      type="number"
                      bind:value={frag.index}
                      min="0"
                      style="width:5rem"
                      data-testid="rule-form-fragment-pathsegment-input-{idx}"
                    />
                  </label>
                {:else if frag.type === 'Template'}
                  <textarea
                    bind:value={frag.template}
                    rows="5"
                    class="template-textarea"
                    placeholder={t('e.g. {0}', '{"id":"{{path.id}}","code":"{{path.id | first(3)}}"}')}
                    aria-label={t('Template')}
                    data-testid="rule-form-fragment-template-textarea-{idx}"></textarea>
                  <div class="template-help">
                    <span class="field-hint">
                      <strong>{t('Variables:')}</strong> <code>{`{{path.name}}`}</code>, <code>{`{{query.id}}`}</code>,
                      <code>{`{{uuid}}`}</code>, <code>{`{{now_ms}}`}</code>, <code>{`{{fake.CompanyName}}`}</code>,
                      <code>{`{{seq}}`}</code>
                    </span>
                    <span class="field-hint">
                      <strong>{t('Pipes:')}</strong> <code>| lower</code>, <code>| upper</code>,
                      <code>| capitalize</code>, <code>| first(N)</code>, <code>| last(N)</code>,
                      <code>| substr(start,len)</code>, <code>| replace("a","b")</code>, <code>| prepend("x")</code>,
                      <code>| append("x")</code>, <code>| default("val")</code>, <code>| length</code>,
                      <code>| trim</code>. {t('Single braces { } are literal text.')}
                    </span>
                  </div>
                {/if}
              </div>
            </div>
          {/each}
          <button
            type="button"
            class="btn btn-sm btn-outline"
            onclick={addFragment}
            data-testid="rule-form-fragment-add-button"
          >
            {t('+ Add a fragment')}
          </button>
        </div>
      {:else if responseMode === 'events'}
        <div class="sub-section">
          <strong>{t('Events')}</strong>
          <RuleEventsEditor
            events={streamEvents}
            {cutAt}
            onUpdate={(v) => (streamEvents = v)}
            onCutChange={(v) => (cutAt = v)}
          />
        </div>
      {:else if responseMode === 'file'}
        {#await import('./RuleFileField.svelte') then { default: RuleFileField }}
          <RuleFileField {file} onChoose={chooseFile} />
        {/await}
      {:else if responseMode === 'empty'}
        <p class="section-help" style="margin-top: var(--space-2)">
          {t('The response will be 204 No Content, without a body.')}
        </p>
      {/if}

      <RuleScriptSlot
        id="rule-script"
        toggleLabel={t('Custom script')}
        enabled={scriptEnabled}
        code={scriptCode}
        onToggle={(v) => (scriptEnabled = v)}
        onCodeInput={(v) => (scriptCode = v)}
        validation={scriptValidation}
        onValidate={handleValidateScript}
        rows={8}
        placeholder={t(
          '// Rhai examples:\n// Return a simple value:\nlet id = request.path.id;\n`user_${id}`\n\n// Return an object (available as {{script.field}}):\n#{ name: "Alice", age: "30" }',
        )}
      >
        {#snippet help()}{@render mainScriptHelp()}{/snippet}
      </RuleScriptSlot>

      <div class="sub-section chaos-section">
        <ToggleSwitch
          label={t('Chaos mode')}
          name="chaos"
          checked={chaosEnabled}
          onchange={(v) => (chaosEnabled = v)}
        />
        {#if chaosEnabled}
          <div class="chaos-fields">
            <label>
              {t('Fixed latency (ms)')}
              <input
                type="number"
                bind:value={chaos.delay_ms}
                min="0"
                max="30000"
                data-testid="rule-form-chaos-delay-input"
              />
            </label>
            <label>
              {t('Minimum latency (ms)')}
              <input
                type="number"
                bind:value={chaos.delay_min_ms}
                min="0"
                max="30000"
                data-testid="rule-form-chaos-delay-min-input"
              />
            </label>
            <label>
              {t('Maximum latency (ms)')}
              <input
                type="number"
                bind:value={chaos.delay_max_ms}
                min="0"
                max="30000"
                data-testid="rule-form-chaos-delay-max-input"
              />
            </label>
            <label>
              {t('Error rate (0-1)')}
              <input
                type="number"
                bind:value={chaos.error_rate}
                min="0"
                max="1"
                step="0.05"
                data-testid="rule-form-chaos-error-rate-input"
              />
            </label>
            <label>
              {t('What the error is')}
              <select
                value={chaos.fault ?? ''}
                onchange={(e) => chooseFault(e.currentTarget.value)}
                data-testid="rule-form-chaos-fault-select"
              >
                <option value="">{t('an error status')}</option>
                {#each FAULTS as fault}
                  <option value={fault}>{faultText(fault)}</option>
                {/each}
              </select>
            </label>
            {#if !chaos.fault}
              <label>
                {t('Error status')}
                <input
                  type="number"
                  bind:value={chaos.error_status}
                  min="400"
                  max="599"
                  data-testid="rule-form-chaos-error-status-input"
                />
              </label>
            {/if}
            <label>
              {t('Speed of the body (bytes per second)')}
              <input
                type="number"
                bind:value={chaos.bytes_per_second}
                min="1"
                data-testid="rule-form-chaos-speed-input"
              />
            </label>
            <label>
              {t('Calls at most, then 429')}
              <input
                type="number"
                bind:value={limit.calls}
                min="1"
                required={!!limit.seconds}
                data-testid="rule-form-chaos-limit-calls-input"
              />
            </label>
            <label>
              {t('Every (seconds)')}
              <input
                type="number"
                bind:value={limit.seconds}
                min="1"
                max="86400"
                placeholder="60"
                data-testid="rule-form-chaos-limit-seconds-input"
              />
            </label>
          </div>
          <span class="field-hint">
            {t('When min and max are set, the latency is random in that range (the fixed latency is ignored).')}
          </span>
        {/if}
      </div>
    </div>
  </fieldset>
{/if}

<style>
  .legend-toggle {
    background: none;
    border: none;
    font: inherit;
    font-weight: var(--weight-strong);
    font-size: var(--text-m);
    cursor: pointer;
    padding: 0;
    color: var(--color-text);
  }

  .mode-selector {
    display: flex;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
    flex-wrap: wrap;
  }
  .mode-btn {
    font-size: var(--text-m);
    font-weight: var(--weight-medium);
    cursor: pointer;
    padding: var(--space-1-5) var(--space-3);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    background: var(--color-bg);
    color: var(--color-text);
    font-family: inherit;
  }
  .mode-btn:hover {
    border-color: var(--color-primary);
  }
  .mode-btn[aria-checked='true'] {
    border-color: var(--color-primary);
    background: var(--color-selected);
    font-weight: var(--weight-strong);
  }
  .mode-btn[aria-checked='true']::before {
    content: '';
    display: inline-block;
    width: var(--space-2);
    height: var(--space-2);
    margin-right: var(--space-1-5);
    border-radius: var(--radius-round);
    background: currentColor;
  }
  .response-metadata {
    display: grid;
    grid-template-columns: 8rem minmax(0, 1fr);
    gap: var(--space-4);
  }
  .response-headers strong {
    display: block;
    margin-bottom: var(--space-1);
  }
  @media (max-width: 40rem) {
    .response-metadata {
      grid-template-columns: minmax(0, 1fr);
      gap: var(--space-1);
    }
    .header-row {
      flex-wrap: wrap;
    }
    .header-row input:first-child {
      flex-basis: 100%;
    }
  }

  .open-detail-button,
  .back-to-paste-button {
    margin-top: var(--space-2);
  }

  .header-row {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    margin-bottom: var(--space-1-5);
  }
  .header-row input {
    flex: 1;
    min-width: 0;
    padding: var(--space-1-5) var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    font-size: var(--text-m);
  }

  .fragment-card {
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    padding: var(--space-3);
    margin-bottom: var(--space-2);
    background: var(--color-bg);
  }
  .fragment-header {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .fragment-header select {
    flex: 1;
    min-width: 0;
    padding: var(--space-1-5) var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    font-size: var(--text-m);
  }
  .fragment-actions {
    display: flex;
    gap: var(--space-1);
    flex-shrink: 0;
  }
  .fragment-body {
    margin-top: var(--space-2);
  }
  .fragment-body textarea {
    width: 100%;
    padding: var(--space-1-5) var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    font-size: var(--text-m);
    font-family: var(--font-code);
    resize: vertical;
  }
  .fragment-body select {
    width: 100%;
    padding: var(--space-1-5) var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    font-size: var(--text-m);
    margin-bottom: var(--space-1-5);
  }
  .frag-index {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 1.5rem;
    height: 1.5rem;
    border-radius: var(--radius-round);
    background: var(--color-primary);
    color: var(--color-on-primary);
    font-size: var(--text-xs);
    font-weight: var(--weight-heavy);
    flex-shrink: 0;
  }
  .frag-info {
    font-size: var(--text-s);
    color: var(--color-text-muted);
    font-style: italic;
    margin: 0;
  }

  .text-area {
    width: 100%;
    padding: var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    font-size: var(--text-m);
    font-family: inherit;
    resize: vertical;
  }
  .template-textarea {
    min-height: 5rem;
  }
  .template-help {
    margin-top: var(--space-1-5);
    display: flex;
    flex-direction: column;
    gap: var(--space-0-5);
  }
  .template-help code {
    background: var(--color-bg);
    padding: var(--space-0-5) var(--space-1);
    border-radius: var(--radius-s);
    font-size: var(--text-s);
  }

  .pick-row {
    display: flex;
    gap: var(--space-1-5);
    align-items: center;
    margin-bottom: var(--space-1);
  }
  .pick-row input {
    flex: 1;
    min-width: 0;
    padding: var(--space-1-5) var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    font-size: var(--text-m);
  }

  .inline-label {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-m);
    font-weight: var(--weight-medium);
    margin-bottom: var(--space-1-5);
  }
  .inline-label input {
    padding: var(--space-1-5) var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    font-size: var(--text-m);
  }

  .chaos-section {
    border-top-color: var(--color-warning);
  }
  .chaos-fields {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    margin-top: var(--space-2);
  }
  .chaos-fields label {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    font-size: var(--text-m);
    min-width: 8rem;
  }
  .chaos-fields :is(input, select) {
    padding: var(--space-1-5) var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    font-size: var(--text-m);
  }
</style>
