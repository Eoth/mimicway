[English](../en/verify-calls.md)

# Vérifier ce que l'application a appelé

Un mock dit ce que l'application reçoit. Un test a souvent besoin de savoir aussi ce que l'application a **envoyé** : le paiement a-t-il été demandé, une seule fois, avec le bon montant ? `POST /api/verify` cherche des appels dans le [journal des requêtes](request-log.md) et compare leur nombre à celui que vous attendez.

## Dans un test

Trois étapes : effacer le journal, faire travailler l'application, vérifier. Ces deux exemples fonctionnent tels quels avec [examples/payment-flow.json](../../examples/payment-flow.json), importé dans Mimicway ; `placeOrder` est la place de votre application.

Avec Java et JUnit 5 :

```java
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpRequest.BodyPublishers;
import java.net.http.HttpResponse.BodyHandlers;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

class PaymentTest {
    static final String MIMICWAY = "http://localhost:7342";
    final HttpClient http = HttpClient.newHttpClient();

    @BeforeEach
    void forgetEarlierCalls() throws Exception {
        send("DELETE", "/api/logs", "");
    }

    @Test
    void anOrderIsPaidOnce() throws Exception {
        placeOrder(42);

        verifyCalls("""
            {
              "method": "POST",
              "path": "/payments/payments",
              "conditions": {"all_of": [
                {"source": {"type": "JsonPointer", "key": "/amount"}, "operator": {"type": "Eq", "value": "42"}}
              ]},
              "count": 1
            }
            """);
    }

    void verifyCalls(String expectation) throws Exception {
        String verdict = send("POST", "/api/verify", expectation);
        assertTrue(verdict.contains("\"verified\":true"), verdict);
    }

    /** Stands for the application under test: it calls the payment API, which Mimicway mocks. */
    void placeOrder(int amount) throws Exception {
        send("POST", "/payments/payments", "{\"amount\": " + amount + "}");
    }

    String send(String method, String path, String json) throws IOException, InterruptedException {
        var request = HttpRequest.newBuilder(URI.create(MIMICWAY + path))
            .header("Content-Type", "application/json")
            .method(method, BodyPublishers.ofString(json));
        return http.send(request.build(), BodyHandlers.ofString()).body();
    }
}
```

Avec JavaScript, ici avec le lanceur de tests de Node :

```js
import assert from 'node:assert/strict';
import { beforeEach, test } from 'node:test';

const MIMICWAY = 'http://localhost:7342';

const send = (method, path, json) =>
  fetch(MIMICWAY + path, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: json && JSON.stringify(json),
  });

async function verifyCalls(expectation) {
  const verdict = await (await send('POST', '/api/verify', expectation)).json();
  assert.ok(verdict.verified, verdict.message ?? verdict.error);
}

// Stands for the application under test: it calls the payment API, which Mimicway mocks.
const placeOrder = (amount) => send('POST', '/payments/payments', { amount });

beforeEach(() => send('DELETE', '/api/logs'));

test('an order is paid once', async () => {
  await placeOrder(42);

  await verifyCalls({
    method: 'POST',
    path: '/payments/payments',
    conditions: {
      all_of: [{ source: { type: 'JsonPointer', key: '/amount' }, operator: { type: 'Eq', value: '42' } }],
    },
    count: 1,
  });
});
```

## Ce qu'on peut demander

| Champ | Sens |
|---|---|
| `method` | Toute méthode s'il est absent |
| `path` | Le chemin tel que l'application l'appelle, nom du service compris : `/payments/payments/{id}/capture`. `{id}` tient lieu d'un segment, `*` de tout le reste. Tout chemin s'il est absent |
| `service`, `group` | Les appels de ce service seulement. Le nom va avec son groupe, quand il en a un |
| `conditions` | Celles d'une [règle](matching-rules.md), toutes celles de `all_of` et une de `any_of` : un en-tête, un paramètre, un champ du corps |
| `count` | Le nombre exact d'appels, `0` pour « jamais appelé » |
| `at_least`, `at_most` | Un minimum, un maximum, ou les deux |

Sans nombre, un appel suffit. Un champ ou un service qui n'existe pas, une méthode mal écrite ou un chemin sans son `/` est refusé par un 400 ou un 422 : une telle erreur rendrait sinon « jamais appelé » vrai.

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

- `undecided` compte les appels de cette méthode et de ce chemin dont une condition ne peut pas être vérifiée : le corps a été coupé dans le journal, l'en-tête est un identifiant, ou l'appel a été relayé sans être lu.
- `dropped` compte les appels sortis d'un journal plein depuis qu'il a été effacé : « exactement 1 » et « au plus 1 » ne peuvent alors plus être affirmés, « au moins 1 » le peut encore.

## Plusieurs séries de tests à la fois

Effacer le journal l'efface pour tout le monde. Quand des séries partagent une instance, n'effacez pas : faites envoyer par l'application un en-tête ou un paramètre propre à la série, et ajoutez-le aux conditions.

## Prérequis et limites

- Aucun prérequis : disponible dans toute installation. Avec l'authentification, un utilisateur vérifie les appels des services auxquels il a accès.
- Le journal garde les 200 derniers appels, jusqu'à 10 000 avec `REQUEST_LOG_MAX_ENTRIES`, et 16 Kio de chaque corps, ou plus avec `REQUEST_LOG_MAX_BODY_SIZE`. Multipliez les deux pour la mémoire qu'il peut prendre.
- Un appel est dans le journal une fois que Mimicway y répond. Une application qui appelle en arrière-plan n'a peut-être pas encore appelé : attendez le signe qu'elle a fini, ou vérifiez de nouveau.
- Un appel que Mimicway refuse avant de lire ses règles (un corps de plus de 10 Mio, un service inconnu) n'est pas dans le journal. Les messages Kafka non plus, et un [rappel](callbacks.md) ne compte pas : c'est Mimicway qui le fait.
- Une vérification a au plus 20 conditions, et ne lit aucune [table](data-tables.md).
