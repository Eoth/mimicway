[English](../en/service-state.md)

# Des réponses qui changent d'un appel à l'autre

Beaucoup d'API fonctionnent en deux temps, « lancer, puis demander jusqu'à ce que ce soit fini » : une construction tourne, puis se termine ; un import échoue, puis réussit une fois corrigé ; un flux est coupé à la première lecture, et entier à la suivante. Les règles d'un service suivent cela grâce à un **état** : le service est dans un seul état à la fois, une règle peut ne répondre que dans un état, et une règle peut faire passer le service à un autre état.

## Écrire les règles

Tout service commence dans l'état `start`. Dans le [formulaire d'une règle](matching-rules.md), ouvrez **« État du service (facultatif) »**, sous les conditions :

- **Seulement dans l'état** : la règle répond quand le service est dans cet état et que ses conditions sont remplies. Vide : dans tous les états.
- **Puis passer à l'état** : l'état du service une fois que la règle a répondu. Vide : il n'en change pas.
- **Après combien de réponses** : 1 par défaut. Avec 2, la règle répond deux fois, et l'appel suivant trouve le service dans l'autre état.

Un état est un nom que vous choisissez, de 64 caractères au plus, comparé tel qu'il est écrit.

![Les trois champs d'une règle : seulement dans l'état « start », puis passer à « finished », après 2 réponses](screenshots/service-state-rule.png)

Une construction interrogée jusqu'à sa fin demande deux règles sur le même chemin :

| Règle | Seulement dans l'état | Répond | Puis passe à |
|---|---|---|---|
| `in-progress` | `start` | 202, `{"status": "running"}` | `finished`, après 2 réponses |
| `finished` | `finished` | 200, `{"status": "success"}` | |

Les appels reçoivent 202, 202, 200, puis toujours 200. Une troisième règle sur `POST /builds`, qui passe à `start`, relance la construction. Quand plusieurs appels arrivent en même temps, la règle donne quand même deux réponses, pas une de plus.

Une règle compte une réponse dès qu'elle est choisie : une panne simulée, un flux coupé ou un relais dont le service réel ne répond pas comptent aussi.

Dans le fichier de la configuration, ou dans un export :

```json
"state": { "only_in": "start", "go_to": "finished", "after": 2 }
```

## Voir l'état, et le changer

- **La page du service** montre l'état dès qu'une de ses règles en parle. « Relire l'état » le relit, la liste en choisit un autre, et « Revenir au départ » ramène à `start`.
- **Le [journal des requêtes](request-log.md)** écrit, après le nom de la règle, l'état que chaque appel a trouvé : `in-progress [start]`.
- **Le [testeur de règle](rule-tester-and-conflicts.md)** dit si l'état trouvé par un appel laisse la règle répondre.
- **Un [template](responses-and-templates.md)** le lit par `{{state}}` : l'état dans lequel l'appel a reçu sa réponse, avant que la règle ne change celui du service.
- **L'API** le lit et le fixe, pour préparer un test :

```bash
curl http://localhost:7342/api/services/builds/state
curl -X PUT http://localhost:7342/api/services/builds/state \
  -H 'Content-Type: application/json' -d '{"state": "start"}'
```

![La page d'un service dans l'état « finished », avec les boutons pour relire l'état et revenir au départ](screenshots/service-state-page.png)

## Prérequis et limites

- Aucun prérequis : disponible dans toutes les installations, pour les services en mode mock.
- L'état est gardé en mémoire. Il revient à `start` quand Mimicway redémarre, quand le service change (ses règles comprises) et quand toute la configuration est remplacée.
- Il y a un état par service, partagé par tous ses clients : deux séries de tests lancées en même temps sur le même service changent le même état. Donnez à chacune son propre service.
- Un appel refusé avant que la règle réponde, au-delà de sa [limite d'appels](responses-and-templates.md#mode-chaos--pannes-et-lenteurs-à-la-demande) ou pour une [heure](frozen-time.md) illisible, ne compte pas comme une réponse.
- Les règles qui parlent d'un état ne répondent pas aux [messages Kafka](kafka-messaging.md).
