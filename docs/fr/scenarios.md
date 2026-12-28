[English](../en/scenarios.md)

# Une autre réponse pour le test qui la demande

Pour tester une erreur, il faut que le mock réponde une erreur : un paiement refusé, un service qui met 30 secondes. Modifier la règle pour cela casse les autres tests qui utilisent la même instance à ce moment-là. Avec les **scénarios**, une règle contient plusieurs réponses, chacune sous un nom, et chaque requête dit laquelle elle veut.

## Écrire les scénarios

Dans le [formulaire d'une règle](matching-rules.md), ouvrez **« Scénarios (facultatif) »**, sous la réponse, et cliquez sur **« + Scénario »**. La nouvelle fiche part d'une copie de la réponse habituelle, montrée à côté, sans son délai ni son [mode chaos](responses-and-templates.md) : donnez-lui un nom, puis changez le code, le délai, les en-têtes ou le corps.

![Les scénarios d'une règle, côte à côte : la réponse habituelle, le scénario « refused » qui répond 402, et le scénario « timeout » qui répond 504 après 300 ms](screenshots/scenarios-form.png)

Le corps s'écrit comme dans le [template avancé](responses-and-templates.md) : `{{path.id}}` y est remplacé.

## En demander un

Une requête nomme son scénario à l'un de ces endroits, lus dans cet ordre :

| Où | Exemple | Quand c'est utile |
|---|---|---|
| Un en-tête | `X-Mimicway-Scenario: refused` | Le test appelle lui-même l'API, ou pilote un navigateur avec un outil qui ajoute un en-tête à chaque appel de la page. |
| L'adresse | `?mimicway-scenario=refused` | L'adresse de l'API est un réglage du test. |
| Un cookie | `mimicway-scenario=refused` | La page et l'API qu'elle appelle ont la même adresse, derrière un même reverse proxy par exemple. Une page d'une autre adresse n'envoie pas ses cookies à Mimicway : utilisez l'en-tête. |

```bash
curl http://localhost:7342/bank/payments/7                                       # 200, la réponse habituelle
curl -H 'X-Mimicway-Scenario: refused' http://localhost:7342/bank/payments/7     # 402
```

Rien ne change sur le serveur : deux séries de tests reçoivent des scénarios différents au même moment. Pour basculer ensemble les règles de plusieurs services, réunissez leurs scénarios dans une [situation](situations.md).

Une requête qui ne nomme aucun scénario reçoit la réponse habituelle, et celle qui en nomme un que la règle n'a pas aussi. Le même nom peut donc partir avec tous les appels d'un test : seules les règles qui l'ont répondent autrement.

Le scénario ne change que la réponse. La règle est choisie comme avant, par sa méthode, son sous-chemin, ses conditions et son [état](service-state.md), et son script s'exécute.

## Voir lequel a répondu

Le détail d'une requête, dans le [journal des requêtes](request-log.md), donne le scénario avec lequel elle a été servie. La liste des règles nomme les scénarios de chacune.

Dans le fichier de configuration, ou dans un export :

```json
"scenarios": [{ "name": "refused", "response": { "status": 402, "headers": [], "body": [] } }]
```

## Prérequis et limites

- Aucun prérequis : disponible dans toutes les installations, pour les règles qui répondent par une réponse simulée. Une règle qui relaie vers le vrai service n'a pas de scénario.
- Une règle a au plus 20 scénarios. Un nom a de 1 à 64 lettres sans accent, chiffres, points, tirets ou tirets bas, et se compare tel qu'il est écrit : `Timeout` n'est pas `timeout`.
- Le premier nom trouvé est celui qui compte : un en-tête dont la règle n'a pas le nom donne la réponse habituelle, quoi que dise le cookie.
- Un corps en plusieurs parties, ou un [flux d'événements](responses-and-templates.md), est copié et gardé tel quel dans un scénario ; la fiche peut seulement le remplacer par un texte.
- Les [messages Kafka](kafka-messaging.md) reçoivent la réponse habituelle, et les requêtes auxquelles répond une [collection](collections.md) aussi.
