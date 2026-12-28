// A rule read as a sentence, for who does not write rules: `When GET /shop/users/{id} is called with query parameter
// "plan" equal to "vip", answer 200 with {"discount": 20}.` The names of the configuration file (`QueryParam`, `Eq`)
// never show. Computed while rendering, so that it follows a change of language.
import { conditionPhrase, cut } from './condition-labels.js';
import { buildServiceTestUrl } from './service-url.js';
import { getLocale, t, tCount } from './i18n.svelte.js';

/** The path a rule answers, from the root of Mimicway: that of its service, then its own. */
export function rulePath(service, groupCode, subPath) {
  const base = buildServiceTestUrl({ name: service.name, listenPath: service.listen_path, groupCode });
  const own = (subPath ?? '').replace(/^\/+/, '');
  if (subPath === null || subPath === undefined || subPath === '') return base;
  return `${base.replace(/\/?\*?$/, '')}/${own}`;
}

const list = (type, items) => new Intl.ListFormat(getLocale(), { type }).format(items);

// The parts of a body that are drawn when it is sent (an identifier, a fake name) have no text to show.
const bodyText = (body) => (body ?? []).map((part) => part.value ?? part.template ?? '…').join('');

function answer({ action, response }) {
  if (action === 'proxy') return t('send the call to the real service');
  const events = response.events?.events?.length;
  if (events) return tCount(events, 'answer {1} with {0} event', 'answer {1} with {0} events', response.status);
  if (response.file) return t('answer {0} with the file "{1}"', response.status, response.file.name);
  const body = cut(bodyText(response.body), 60);
  return body ? t('answer {0} with {1}', response.status, body) : t('answer {0} without a body', response.status);
}

function stateSentences(state) {
  const said = [];
  if (state?.only_in) said.push(t('Only in the state "{0}".', state.only_in));
  if (state?.go_to) {
    said.push(
      tCount(
        state.after ?? 1,
        'The service then goes to the state "{1}".',
        'After {0} answers, the service goes to the state "{1}".',
        state.go_to,
      ),
    );
  }
  return said;
}

function callbackSentence({ action, response }) {
  if (action === 'proxy' || !response.callbacks?.length) return [];
  const calls = response.callbacks.map(({ method, url }) => `${method} ${cut(url, 60)}`);
  return [t('Mimicway then calls {0}.', list('conjunction', calls))];
}

export function ruleSentence(rule, path) {
  const address = `${rule.method} ${path}`;
  const { all_of = [], any_of = [] } = rule.conditions ?? {};
  const asked = all_of.map(conditionPhrase);
  if (any_of.length) asked.push(list('disjunction', any_of.map(conditionPhrase)));
  const sentence = asked.length
    ? t('When {0} is called with {1}, {2}.', address, list('conjunction', asked), answer(rule))
    : t('When {0} is called, {1}.', address, answer(rule));
  return [sentence, ...callbackSentence(rule), ...stateSentences(rule.state)].join(' ');
}
