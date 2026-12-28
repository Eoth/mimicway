[English](../en/callbacks.md)

# Rappeler après la réponse : les webhooks

Beaucoup d'API répondent « accepté », puis vous appellent plus tard : le paiement est fait, le document est prêt. Avec les **rappels**, une règle répond, puis Mimicway fait cet appel, avec les valeurs de la requête à laquelle elle a répondu.

## Écrire un rappel

Dans le [formulaire d'une règle](matching-rules.md), ouvrez **« Rappels (facultatif) »**, sous la réponse, et cliquez sur **« + Rappel »** :

![Un rappel dans le formulaire d'une règle : un POST vers l'adresse donnée par la requête, 300 ms après la réponse, avec le numéro du paiement dans son corps](screenshots/callbacks-form.png)

- **Adresse à appeler** : écrite en entier (`http://localhost:3000/hooks/paid`), ou prise dans la requête (`{{body.callback_url}}`), comme le font beaucoup d'API de paiement.
- **Attente avant** : comptée depuis la fin de la réponse, ou du rappel précédent. La réponse est finie une fois en route : un client qui lit lentement peut encore avoir ses dernières centaines de kilo-octets à recevoir.
- **Méthode, en-têtes et corps** : l'adresse, les valeurs des en-têtes et le corps sont des [templates](responses-and-templates.md#variables), comme dans la réponse : `{{body.id}}` est un champ de la requête, et une valeur calculée par le [script](rhai-scripts.md) de la règle, une signature par exemple, s'y trouve aussi. Un corps en JSON part avec `Content-Type: application/json` quand aucun en-tête ne dit autre chose.

Une règle peut faire plusieurs appels (« en cours », puis « payé ») : ils partent l'un après l'autre, dans l'ordre où ils sont écrits.

## Essayer

Cette règle d'un service `pay` répond 202, puis appelle l'adresse que donne la requête :

```json
"response": {
  "status": 202,
  "headers": [],
  "body": [{ "type": "Template", "template": "{\"id\": \"{{body.id}}\", \"status\": \"accepted\"}" }],
  "callbacks": [
    {
      "url": "{{body.callback_url}}",
      "delay_ms": 2000,
      "headers": [{ "name": "X-Event", "value": "payment.paid" }],
      "body": "{\"id\": \"{{body.id}}\", \"status\": \"paid\"}"
    }
  ]
}
```

```bash
curl http://localhost:7342/pay -d '{"id": "p-42", "callback_url": "http://localhost:3000/hooks/paid"}'
```

Deux secondes plus tard, `http://localhost:3000/hooks/paid` reçoit `{"id": "p-42", "status": "paid"}`.

## Voir ce qu'il est devenu

Chaque rappel a sa propre ligne dans le [journal des requêtes](request-log.md), une fois qu'on lui a répondu ou qu'il a échoué : son mode est « callback », ses détails donnent l'adresse, le statut de la réponse et le corps envoyé. Quand rien n'a répondu, ils disent pourquoi : rien n'écoute à cette adresse, pas de réponse à temps, une adresse qui n'en est pas une une fois les valeurs de la requête en place.

## Un scénario et ses propres rappels

Chaque [scénario](scenarios.md) a les rappels de sa propre réponse : « refused » peut rappeler avec un autre corps, ou pas du tout. Un nouveau scénario commence avec ceux de la réponse habituelle, et sa carte les retire en un clic. Pour en donner d'autres à un scénario, écrivez-les dans le fichier de la configuration.

## Prérequis et limites

- Aucun prérequis : disponible dans toute installation, pour les règles qui répondent par une réponse mockée. Un [message Kafka](kafka-messaging.md) n'en fait aucun, ni le [testeur de règle](rule-tester-and-conflicts.md).
- Une réponse a au plus 5 rappels, de 1 Mio chacun au plus avec une adresse de 8 Kio au plus, et chacun attend 10 minutes au plus. Son serveur a 10 secondes pour répondre. Rien n'est renvoyé après un échec, et une redirection n'est pas suivie.
- Un appel que le [mode chaos](responses-and-templates.md#mode-chaos--pannes-et-lenteurs-à-la-demande) refuse, fait échouer ou coupe ne fait aucun rappel.
- Ceux qui attendent sont en mémoire : ils sont perdus quand Mimicway s'arrête, ou quand leur service est supprimé, renommé ou déplacé. Ensemble, ceux de tous les services tiennent 32 Mio au plus, chacun comptant pour 8 Kio au moins (quelque 4 000 petits) ; au-delà, un rappel n'est pas envoyé et le journal le dit.
- Quand l'administrateur liste les cibles permises (`PROXY_ALLOWED_TARGETS`), les rappels suivent la liste. Sans liste, ils vont partout, sauf vers les adresses de lien local et celles où les clouds gardent leurs métadonnées ; et dès que Mimicway sert d'autres machines que la sienne, une adresse **que donne la requête** ne peut pas être celle de la boucle locale (`localhost`, `127.0.0.1`) : écrivez une telle adresse dans la règle. Les autres adresses de la machine lui restent ouvertes. Le [modèle de sécurité](security.md) dit pourquoi.
- Un rappel n'appelle jamais l'API de gestion d'un Mimicway. Celui qui atteint une règle ayant des rappels les déclenche aussi, trois fois de suite au plus : une règle qui s'appelle elle-même s'arrête d'elle-même.
