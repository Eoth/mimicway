[English](../en/verify-calls.md)

# Vérifier ce que l'application a appelé

Un mock dit ce que l'application reçoit. Un test a souvent besoin de savoir aussi ce que l'application a **envoyé** : le paiement a-t-il été demandé, une seule fois, avec le bon montant ? `POST /api/verify` cherche des appels dans le [journal des requêtes](request-log.md) et compare leur nombre à celui que vous attendez.

## Dans un test

Mimicway fournit deux petits clients, pour Java et pour JavaScript, qui chargent les simulations, [repartent de zéro](#repartir-de-zéro-entre-deux-tests) et vérifient. Copiez leurs fichiers source dans vos tests : ils n'ont besoin de rien d'autre que du cadre de test. Les exemples tournent tels quels avec [examples/payment-flow.json](../../examples/payment-flow.json) ; `placeOrder` tient la place de votre application.

### Java et JUnit

Copiez [`Mimicway.java`, `Calls.java` et `MimicwayExtension.java`](../../helpers/java/src/main/java/io/github/eoth/mimicway/) (Java 11 ou plus récent, JUnit 5 ou 6). L'extension charge les simulations une fois, et repart de zéro avant chaque test :

```java
import static io.github.eoth.mimicway.Calls.to;

import io.github.eoth.mimicway.MimicwayExtension;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpRequest.BodyPublishers;
import java.net.http.HttpResponse.BodyHandlers;
import java.nio.file.Path;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.extension.RegisterExtension;

class PaymentTest {
    @RegisterExtension
    static final MimicwayExtension mimicway =
        MimicwayExtension.at("http://localhost:7342").loading(Path.of("payment-flow.json"));

    @Test
    void anOrderIsPaidOnce() throws Exception {
        placeOrder(42);

        mimicway.verify(to("POST", "/payments/payments").withJson("/amount", 42).times(1));
    }

    /** Stands for the application under test: it calls the payment API, which Mimicway mocks. */
    void placeOrder(int amount) throws Exception {
        var request = HttpRequest.newBuilder(URI.create(mimicway.url() + "/payments/payments"))
            .header("Content-Type", "application/json")
            .POST(BodyPublishers.ofString("{\"amount\": " + amount + "}"));
        HttpClient.newHttpClient().send(request.build(), BodyHandlers.discarding());
    }
}
```

Avec [Testcontainers](https://testcontainers.com/), ajoutez `MimicwayContainer.java`, et la classe démarre sa propre instance :

```java
    static final MimicwayContainer container = new MimicwayContainer("ghcr.io/eoth/mimicway:0.6.0");

    @RegisterExtension
    static final MimicwayExtension mimicway =
        MimicwayExtension.with(container::started).loading(Path.of("payment-flow.json"));
```

### JavaScript

Copiez [`mimicway.mjs`](../../helpers/js/mimicway.mjs) (Node 20 ou plus récent). Avec le lanceur de tests de Node :

```js
import { before, beforeEach, test } from 'node:test';
import { Mimicway, calls } from './mimicway.mjs';

const mimicway = new Mimicway('http://localhost:7342');

// Stands for the application under test: it calls the payment API, which Mimicway mocks.
const placeOrder = (amount) =>
  fetch(`${mimicway.url}/payments/payments`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ amount }),
  });

before(() => mimicway.load('payment-flow.json'));
beforeEach(() => mimicway.reset());

test('an order is paid once', async () => {
  await placeOrder(42);

  await mimicway.verify(calls('POST', '/payments/payments').withJson('/amount', 42).times(1));
});
```

Avec un autre lanceur, seule la première ligne change :

- Vitest : `import { beforeAll as before, beforeEach, test } from 'vitest';`
- Playwright : `import { test } from '@playwright/test'; const { beforeAll: before, beforeEach } = test;`

Ces lanceurs jouent plusieurs fichiers de tests en même temps, et chaque fichier remettrait les autres à zéro. Des fichiers qui partagent une instance se lancent un par un : `node --test --test-concurrency=1`, `vitest --no-file-parallelism`, `playwright test --workers=1`. Sinon, une vérification qui vient après la remise à zéro d'un autre fichier est refusée, et le dit.

### Un autre langage

Trois appels font de même : `PUT /api/config` avec le fichier exporté, `POST /api/runtime/reset`, puis `POST /api/verify`, dont la réponse contient la phrase de l'échec :

```sh
curl -s http://localhost:7342/api/verify -H 'Content-Type: application/json' -d '{
  "method": "POST",
  "path": "/payments/payments",
  "conditions": {"all_of": [
    {"source": {"type": "JsonPointer", "key": "/amount"}, "operator": {"type": "Eq", "value": "42"}}
  ]},
  "count": 1
}'
```

Sur une instance avec authentification, les trois demandent un [jeton d'API](authentication.md#jetons-dapi) : `Mimicway.at(url).withToken(token)` en Java, `new Mimicway(url, { token })` en JavaScript. Remplacer la configuration demande un jeton d'administration.

## Ce qu'on peut demander

| Champ | Sens |
|---|---|
| `method` | Toute méthode s'il est absent |
| `path` | Le chemin tel que l'application l'appelle, nom du service compris : `/payments/payments/{id}/capture`. `{id}` tient lieu d'un segment, `*` à la fin de tout le reste. Tout chemin s'il est absent |
| `service`, `group` | Les appels de ce service seulement. Le nom va avec son groupe, quand il en a un |
| `conditions` | Celles d'une [règle](matching-rules.md), toutes celles de `all_of` et une de `any_of` : un en-tête, un paramètre, un champ du corps |
| `count` | Le nombre exact d'appels, `0` pour « jamais appelé » |
| `at_least`, `at_most` | Un minimum, un maximum, ou les deux |
| `reset` | Le nombre répondu par `POST /api/runtime/reset` : la vérification est refusée par un 409 si les appels de ses services ont été oubliés depuis, par un autre test, un import ou un journal effacé. Les clients l'envoient |

Sans nombre, un appel suffit. Une erreur qui rendrait « jamais appelé » vrai est refusée par un 400 ou un 422 : un champ ou un service qui n'existe pas, ceux d'une condition compris, un `null`, une méthode mal écrite, un chemin auquel aucun service accessible ne répond ou qu'aucun appel ne peut avoir (`{id}.json`, un `*` avant la fin), un pointeur JSON sans son `/`, un XPath qui est plus que des noms d'éléments.

Une condition lit un appel comme le fait une règle :

- D'un paramètre ou d'un en-tête envoyé deux fois elle lit la dernière valeur, d'un champ de formulaire la première, et d'un élément XML répété le premier, avec ses espaces.
- Un en-tête qui n'est pas fait de texte ASCII est absent.
- « Est égal » compare un nombre d'un corps JSON par sa valeur : `42.50`, `42.5` et `4.25e1` sont le même. Partout ailleurs, dans un texte, un formulaire, un paramètre ou un corps XML, il compare le texte : `42.50` n'est pas `42.5`.

## Lire la réponse

La réponse est un 200, que la vérification tienne ou non : `verified` le dit, et `message` le dit en une phrase, faite pour le message de votre assertion. S'il y a trop peu d'appels, elle nomme les plus proches :

```json
{
  "verified": false,
  "message": "Calls expected: exactly 1; found: 0. Nearest calls: POST /payments/payment (404).",
  "found": 0,
  "undecided": 0,
  "dropped": 0,
  "calls": [],
  "nearest": [{ "method": "POST", "path": "/payments/payment", "status": 404, "service_name": "payments", … }]
}
```

**`verified` n'est vrai que si c'est certain.** Le journal ne garde pas tout, et un test ne doit pas passer sur ce que personne n'a vérifié :

- `undecided` compte les appels de cette méthode et de ce chemin dont une condition ne peut pas être vérifiée : le corps a été coupé dans le journal, l'en-tête est un identifiant, l'appel a été relayé sans être lu, son corps n'est pas encore arrivé, un champ est demandé à un formulaire envoyé en parties (`multipart/form-data`), ou une expression régulière aurait plus de 64 Kio à lire. De même pour un paramètre de chemin que ni `path` ni le service ne nomme.
- `dropped` compte les appels sortis d'un journal plein depuis qu'il a été effacé : « exactement 1 » et « au plus 1 » ne peuvent alors plus être affirmés, « au moins 1 » le peut encore.

## Repartir de zéro entre deux tests

`POST /api/runtime/reset` remet les services comme avant leur premier appel : le journal des requêtes et ses compteurs, l'[état](service-state.md) de chaque service, ses [collections](collections.md), ses limites d'appels, `{{seq}}`, et les [situations](situations.md) actives. Un appel dont la réponse n'est pas finie appartient à ce qui précède : il est oublié aussi, mais ce qu'il écrit dans une collection après la remise à zéro y reste. Les services et leurs règles ne changent pas, ni ce qui est en cours d'observation ou d'enregistrement. Un [rappel](callbacks.md) qui attendait part quand même. Avec l'authentification, la remise à zéro porte sur les services auxquels l'appelant a accès.

La réponse, `{"reset": 12}`, est le nombre à donner aux vérifications qui suivent.

## Plusieurs séries de tests à la fois

Repartir de zéro le fait pour tout le monde. Quand des séries partagent une instance, ne le faites pas : faites envoyer par l'application un en-tête ou un paramètre propre à la série, et ajoutez-le aux conditions.

## Prérequis et limites

- Aucun prérequis : disponible dans toute installation. Avec l'authentification, un utilisateur vérifie les appels des services auxquels il a accès.
- Le journal garde les 200 derniers appels, jusqu'à 10 000 avec `REQUEST_LOG_MAX_ENTRIES`, et 16 Kio de chaque corps, ou plus avec `REQUEST_LOG_MAX_BODY_SIZE`. Multipliez les deux pour la mémoire qu'il peut prendre.
- Un appel compte dès qu'il atteint son service, même pendant qu'il attend sa réponse, et même si l'application renonce avant elle : son statut est alors 0. Une application qui appelle en arrière-plan n'a peut-être pas encore appelé : attendez le signe qu'elle a fini, ou vérifiez de nouveau.
- Un appel qui n'atteint aucun service n'est pas dans le journal : un service inconnu, un chemin avec `..`, un `OPTIONS` (Mimicway y répond lui-même, pour les navigateurs, et une vérification qui en demande un est refusée), et un appel refusé par un 503 parce que trop d'autres sont en cours (`MAX_REQUESTS_IN_FLIGHT`). Les messages Kafka non plus.
- Les appels d'un service vont avec son nom : le renommer, ou renommer son groupe, les oublie.
- Avec une [limite contre les abus](security.md) de 1 200 appels qui modifient quelque chose d'un coup, puis 20 par seconde (`API_WRITES_PER_MINUTE`), dont une remise à zéro et une vérification font deux, une série de tests très rapide reçoit un 429 : augmentez-la pour l'instance des tests.
- Un [rappel](callbacks.md) ne compte pas, puisque c'est Mimicway qui le fait ; celui envoyé à un service de la même instance est un appel de ce service, et y compte.
- Une vérification a au plus 20 conditions, ne lit aucune [table](data-tables.md), et est abandonnée au bout de 5 secondes ; deux se font à la fois, les suivantes attendent.
