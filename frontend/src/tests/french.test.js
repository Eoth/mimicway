// The interface in French. With l10n.test.js, this is the only unit test file that loads the French catalogue: the
// others run in English (setup.js), so that rewording a French translation breaks this file alone, where the French
// texts sit together.
//
// It shows the screens of the pseudo-locale test (helpers/screens.js) as a French user sees them after picking the
// language: each screen is mounted and opened in English, then switched to French the way the language select does it.
// So a message already on screen when the language changes (a form error, a notification) must follow it too: a
// component stores it with `say`, never the text that `t` gave (lib/i18n.svelte.js).
import { render, fireEvent, waitFor, cleanup } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeAll, afterEach } from 'vitest';
import { setLocale } from '../lib/i18n.svelte.js';
import fr from '../locales/fr.json';
import * as api from '../lib/api.js';
import { SCREEN_GROUPS, answerApi, visibleTexts } from './helpers/screens.js';
import ServiceForm from '../lib/components/ServiceForm.svelte';
import RuleTester from '../lib/components/RuleTester.svelte';
import RequestLog from '../lib/components/RequestLog.svelte';
import ApiImporter from '../lib/components/ApiImporter.svelte';

vi.mock('../lib/api.js');

// A few texts each screen shows in French: the catalogue seen in context, on every screen.
const FRENCH_TEXTS = {
  'audit-log': ['Modifications', 'Exporter le journal'],
  app: ['+ Ajouter un service', 'Sans groupe', 'Configurer'],
  'service-form': ['Nom du service', 'URL cible réelle'],
  'service-form-collections': ['Éléments au départ (liste JSON, facultatif)', 'Retirer la collection 1'],
  'service-detail-proxied': ['Modifier le service', 'Utiliser cette suggestion'],
  'service-detail-mocked': ['+ Ajouter une règle', 'Dupliquer', 'Revenir au départ', '2 éléments'],
  'rule-form': [
    'Nom de la règle',
    'Tester contre une requête réelle',
    '✗ Cette règle ne répondrait pas à cette requête',
  ],
  'json-builder': ['Champs de la réponse JSON', '+ Ajouter un champ'],
  'json-builder-nested': ['racine', 'Chemin des données'],
  'json-builder-array-root': ['La réponse est un tableau : ces champs forment son élément.'],
  'json-paste': ['Coller un autre JSON', 'Garder la valeur'],
  'xml-builder': ['Nœuds XML', 'Balise racine :'],
  'xml-paste': ['Coller un autre XML', 'Attributs :'],
  'xml-paste-nested': ['racine', 'Chemin des données'],
  'json-paste-error': ['Analyser et choisir les valeurs', /^JSON invalide : ./],
  'xml-paste-error': [
    'Analyser et choisir les valeurs',
    'XML invalide : vérifiez les balises (noms vides, imbrication incorrecte).',
  ],
  'request-log': ['Journal des requêtes', 'Détail de la requête', '/c1/{id} : 7 créé'],
  'request-log-why': [
    "Aucune règle n'a pris cette requête. La plus proche est « r1 » ; voici ce qui l'a empêchée de répondre.",
    'Une seule de celles-ci suffit :',
    'Copier un rapport',
  ],
  'report-replay': ['Rapport', 'Requête : GET /1'],
  'messaging-log': ['Simuler un message entrant', 'Détail du message'],
  'group-manager': ['Groupes de services', 'Nom du groupe'],
  'backup-manager': ['Sauvegardes de configuration', 'Restaurer'],
  'tcp-manager': ['Mock TCP brut', 'Écoute active'],
  'tcp-manager-new': ["Port d'écoute", 'Créer'],
  'api-importer': ['Règles à créer', '1 sur 1 choisies', "2 remarques sur ce qui n'a pas pu être repris"],
  'config-import': [
    'Impossible à importer',
    'Ses services répondent ici sous /c0d3e, alors que le fichier indique /other.',
    'règles qui diffèrent : r1',
    'Ajouter et remplacer',
  ],
  tutorial: ['Tutoriel : un premier mock', 'Étape 2 sur 5 : Appeler le service', 'Appeler le service'],
  'tutorial-closing': ['Le supprimer et fermer', 'Revenir au tutoriel'],
  'login-form': ['Connexion requise', 'Se connecter', "Le nom d'utilisateur est requis."],
  'login-provider': ['Vous vous connectez sur la page de 10.0.0.1, puis vous revenez ici.'],
  'login-signed-out': [/^Vous êtes déconnecté de Mimicway, pas de 10\.0\.0\.1/],
};

// The English messages whose French differs and that are no French text themselves: one of them on a French screen
// is a text that did not follow the language. A message with values matches whatever fills its placeholders.
const frenchTexts = new Set(Object.values(fr));
const escape = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const ENGLISH_ONLY = Object.keys(fr)
  .filter((message) => fr[message] !== message && !frenchTexts.has(message))
  .filter((message) => /[A-Za-z]{2,}/.test(message.replace(/\{\d+\}/g, '')))
  .map((message) => ({
    message,
    pattern: new RegExp(
      `^${message
        .split(/\{\d+\}/)
        .map(escape)
        .join('.+')}$`,
      's',
    ),
  }));

const shownTexts = (container) =>
  visibleTexts(container)
    .map(({ text }) => text.replace(/\s+/g, ' ').trim())
    .filter(Boolean);

function englishLeft(texts) {
  return texts.filter((text) => ENGLISH_ONLY.some(({ pattern }) => pattern.test(text)));
}

async function switchToFrench(screen, container) {
  if (screen.id === 'app') {
    // The shell switches through its own select, as a user does; a screen alone through setLocale, which that
    // select calls.
    await waitFor(() => expect(container.querySelector('[data-testid="app-language-select"]')).not.toBeNull());
    await fireEvent.change(container.querySelector('[data-testid="app-language-select"]'), { target: { value: 'fr' } });
    await waitFor(() => expect(document.documentElement.lang).toBe('fr'));
  } else {
    await setLocale('fr');
  }
}

describe('the main screens in French', () => {
  beforeAll(() => answerApi(api));

  afterEach(() => cleanup());

  it('names French texts for every screen, and only for them', () => {
    const ids = SCREEN_GROUPS.flatMap(({ screens }) => screens.map(({ id }) => id));
    expect(Object.keys(FRENCH_TEXTS).sort()).toEqual([...ids].sort());
  });

  for (const { name, screens } of SCREEN_GROUPS) {
    it(name, async () => {
      for (const screen of screens) {
        await setLocale('en');
        const { container } = render(await screen.component(), { props: screen.props ?? {} });
        await screen.open?.(container);
        await switchToFrench(screen, container);
        await new Promise((resolve) => setTimeout(resolve, 0));
        const texts = shownTexts(container);
        expect(englishLeft(texts), screen.id).toEqual([]);
        for (const expected of FRENCH_TEXTS[screen.id]) {
          const found =
            expected instanceof RegExp ? texts.some((text) => expected.test(text)) : texts.includes(expected);
          expect(found, `${screen.id}: ${expected}`).toBe(true);
        }
        cleanup();
      }
    });
  }
});

describe('what French writes its own way', () => {
  afterEach(() => cleanup());

  it('a non-breaking space before the colon that follows the script of an error', async () => {
    await setLocale('fr');
    api.testRule.mockResolvedValue({
      method_matches: true,
      sub_path_matches: true,
      path_params: {},
      overall_matched: true,
      body_truncated: false,
      all_of: [],
      any_of: [],
      script_errors: [{ message: 'boom' }],
    });
    const log = {
      timestamp: 1,
      service_name: 'svc-a',
      method: 'GET',
      path: '/svc-a/orders/42',
      mode: 'mock',
      rule_matched: 'r1',
      target_url: null,
      status: 200,
      captured: {
        remaining_path: '/orders/42',
        path_params: {},
        query_params: {},
        headers: {},
        body: '',
        body_truncated: false,
        content_type: null,
      },
    };
    const getDraftRule = () => ({ method: 'GET', subPath: '', allOf: [], anyOf: [], script: 'boom()' });
    const { container, getByTestId } = render(RuleTester, {
      props: { serviceName: 'svc-a', logs: [log], getDraftRule },
    });
    await fireEvent.change(container.querySelector('[data-testid="rule-tester-log-select"]'), {
      target: { value: '0' },
    });
    await fireEvent.click(container.querySelector('[data-testid="rule-tester-test-button"]'));
    await waitFor(() => expect(getByTestId('rule-tester-script-error-script')).toBeInTheDocument());
    expect(getByTestId('rule-tester-script-error-script').textContent.trim()).toBe('Script personnalisé\u00a0: boom');
  });

  it('dates with the day first in the request log', async () => {
    await setLocale('fr');
    const timestamp = new Date('2026-01-15T10:30:00').getTime();
    api.getLogs.mockResolvedValue([
      {
        timestamp,
        service_name: 'svc-a',
        method: 'GET',
        path: '/svc-a/foo',
        mode: 'mock',
        rule_matched: 'r1',
        target_url: null,
        status: 200,
      },
    ]);
    const { container, getByText } = render(RequestLog);
    await waitFor(() => expect(getByText('svc-a')).toBeInTheDocument());
    const shown = container.querySelector('.entry-time').textContent;
    expect(shown).toBe(
      new Date(timestamp).toLocaleString('fr-FR', {
        day: '2-digit',
        month: '2-digit',
        year: '2-digit',
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
      }),
    );
    expect(shown).toMatch(/^15\/01\/26/);
  });
});

describe('The remarks on an imported description', () => {
  it('are asked again in the new language, and what the user chose stays', async () => {
    const conditions = { all_of: [], any_of: [] };
    const rule = (name) => ({ name, method: 'GET', sub_path: '/a', action: 'mock', conditions });
    const said = (reason) => ({
      service: { name: 'pets', real_target_url: '', is_mocked: true, rules: [rule('GET /a 200'), rule('GET /b 200')] },
      skipped: [{ place: 'GET /a 200', reason }],
      skipped_more: 0,
    });
    api.readOpenApi.mockResolvedValueOnce(said('It is empty.')).mockResolvedValueOnce(said('Il est vide.'));
    await setLocale('en');
    const { getByTestId } = render(ApiImporter);
    await fireEvent.input(getByTestId('api-importer-text'), { target: { value: 'the document' } });
    await fireEvent.submit(getByTestId('api-importer-source'));
    await waitFor(() => expect(getByTestId('api-importer-skipped')).toHaveTextContent('It is empty.'));
    await fireEvent.click(getByTestId('api-importer-rule-0'));
    await setLocale('fr');
    await waitFor(() => expect(getByTestId('api-importer-skipped')).toHaveTextContent('Il est vide.'));
    expect(api.readOpenApi).toHaveBeenLastCalledWith('the document');
    expect(getByTestId('api-importer-rule-0')).not.toBeChecked();
  });
});

it('starts a new service in French when the interface is in French', async () => {
  await setLocale('fr');
  const { getByLabelText } = render(ServiceForm);
  expect(getByLabelText('Langue des données fictives')).toHaveValue('fr-FR');
});
