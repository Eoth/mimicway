[English](../en/language-model.md)

# Tester une application qui appelle un modèle de langage

De tels tests paient chaque appel, l'attendent, et reçoivent une réponse différente à chaque fois. Le pack [language-model.json](../../examples/language-model.json) répond à la place du modèle : tout de suite, le même texte pour la même question, et ses pannes à la demande. Il parle le format de conversation que la plupart des fournisseurs acceptent (`/chat/completions`), en flux ou non.

## Diriger l'application vers lui

1. Importez [examples/language-model.json](../../examples/language-model.json) avec le bouton **Import** (voir [Administration](administration.md)).
2. Dans les réglages de l'application, ou de sa bibliothèque cliente, remplacez l'adresse du fournisseur, souvent appelée « base URL », par celle-ci. Toute clé d'API est acceptée.

```
http://localhost:7342/dha3h/model/v1
```

```bash
curl http://localhost:7342/dha3h/model/v1/chat/completions \
  -d '{"model": "mock-large", "seed": 1, "stream": true, "messages": [{"role": "user", "content": "What is a mock?"}]}'
```

La réponse arrive par morceaux, comme celle d'un modèle, puis `data: [DONE]`. Sans `"stream": true`, le même texte arrive d'un bloc.

## La même question, la même réponse

Le modèle, les messages et la graine (`seed`) choisissent le texte : les trois mêmes donnent la même réponse, à l'octet près, sur n'importe quel Mimicway. Changez-en un, et le texte peut changer. C'est l'une de quelques réponses inventées, en anglais : elle ne dit rien de la question.

Pour choisir ce qui est répondu à une question, ajoutez une règle avant les deux autres, sur le même chemin, avec une condition sur le corps comme `/messages/0/content` « contient » `remboursement` (voir [Règles de correspondance](matching-rules.md)), et collez la réponse voulue.

## Ses pannes

| Scénario | Ce que l'application reçoit |
|---|---|
| `rate-limited` | 429, avec `Retry-After: 1` |
| `overloaded` | 503 |
| `wrong-key` | 401 |
| `slow-first-token` | Rien pendant 10 secondes, puis la réponse |
| `stream-cut` | Les premiers morceaux du flux, puis la connexion est perdue ; une réponse d'un bloc n'est pas coupée |

Un test demande sa panne par un en-tête, que la plupart des bibliothèques clientes savent ajouter à chaque appel : `X-Mimicway-Scenario: stream-cut` (voir [les autres façons](scenarios.md#en-demander-un)). Pour voir toute l'application en panne, à la main, activez la [situation](situations.md) du même nom depuis l'écran d'accueil :

![Les situations du groupe language-model sur l'écran d'accueil, avec stream-cut activée](screenshots/language-model-situations.png)

Regardez `slow-first-token` de près : dans un flux, les en-têtes arrivent tout de suite et le premier morceau 10 secondes plus tard. Un client dont la limite de temps s'arrête aux en-têtes attend les 10 secondes sans rien dire.

## Un client dont s'inspirer

[examples/language-model-client.mjs](../../examples/language-model-client.mjs) lit un flux avec Node seul (22 ou plus récent), et distingue un refus, une connexion perdue et un silence. Il pose deux fois la même question, puis demande chaque panne :

```bash
node examples/language-model-client.mjs http://localhost:7342/dha3h/model/v1
```

## Prérequis et limites

- Aucun prérequis : disponible dans toute installation, sans clé ni accès à Internet.
- Le pack répond à `POST /chat/completions` et `GET /models`. Il n'appelle aucun outil, ne suit aucun format demandé pour la réponse, et n'a pas d'« embeddings » : ajoutez une règle pour ceux-là.
- Une requête sans messages reçoit un 400. Les autres champs (`temperature`, `max_tokens`…) sont acceptés et ne changent rien.
- Les nombres de jetons (« tokens ») sont une estimation, un pour quatre caractères. Un flux les donne dans son dernier morceau, demandés ou non.
- La date `created` est toujours la même, pour que deux réponses soient égales.
