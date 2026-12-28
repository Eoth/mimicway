[English](../en/situations.md)

# Basculer plusieurs services d'un coup : les situations

« La banque est en panne » n'est pas la réponse d'une seule règle : le paiement est refusé, la commande reste ouverte, le solde n'arrive pas. Une **situation** réunit, sous un nom, le [scénario](scenarios.md) avec lequel répond chacune de ces règles, dans tous les services d'un [groupe](groups.md). Un clic sur l'écran d'accueil l'active, un autre la quitte.

## Réunir les scénarios

1. Écrivez les scénarios dans les règles : `unavailable` pour le paiement de la banque, `waiting` pour la commande. Voir [Une autre réponse pour le test qui la demande](scenarios.md).
2. Sur l'écran **« Groupes »**, **« Gérer »** ouvre le groupe. Ouvrez **« Situations (facultatif) »** et cliquez sur **« + Situation »**.
3. Donnez-lui un nom, et choisissez le scénario de chaque règle concernée. Les autres règles gardent leur **« Réponse habituelle »**.

![Deux situations d'un groupe : bank-down donne un scénario à une règle de deux services, card-refused à une seule](screenshots/situations-form.png)

Renommer un service, une règle ou un scénario dans son formulaire le renomme dans les situations de son groupe. Une règle mise à la place d'une autre, dans une liste qui garde sa longueur, compte comme cette règle renommée. Une règle ou un scénario supprimé est marqué « n'est plus là », et sa règle donne sa réponse habituelle.

## En activer une

Sur l'écran d'accueil, chaque groupe qui a des situations les montre :

![Les situations du groupe Shops : réponses habituelles, bank-down, qui est active, et card-refused](screenshots/situations-bar.png)

Tant qu'une situation est active, elle reste visible sur tous les écrans, et **« Réponses habituelles »** la quitte. Par l'API :

```bash
curl -X PUT http://localhost:7342/api/groups/Shops/situation \
  -H 'Content-Type: application/json' -d '{"situation": "bank-down"}'   # null pour la quitter
curl http://localhost:7342/api/situations                               # {"Shops": "bank-down"}
```

## Donner la sienne à chaque série de tests

Une situation active est la même pour tout le monde. Une série de tests nomme la sienne dans chaque requête, avec l'en-tête `X-Mimicway-Situation: card-refused`, le paramètre `?mimicway-situation=card-refused` ou un cookie de ce nom (voir [lequel choisir](scenarios.md#en-demander-un)) : deux séries utilisent deux situations au même moment.

| La requête | La règle répond avec |
|---|---|
| Demande un scénario que la règle a | Ce scénario |
| Nomme une situation du groupe | Le scénario de la règle dans cette situation, sinon sa réponse habituelle |
| Nomme une situation que le groupe n'a pas, comme `none` | Sa réponse habituelle, quelle que soit la situation active |
| Ne nomme rien | Le scénario de la règle dans la situation active, sinon sa réponse habituelle |

Le détail d'une requête, dans le [journal des requêtes](request-log.md), donne le scénario et sa situation.

Dans le fichier de configuration, dans un groupe :

```json
"situations": [{ "name": "bank-down", "answers": [{ "service": "bank", "rule": "payment", "scenario": "unavailable" }] }]
```

## Prérequis et limites

- Aucun prérequis : disponible dans toutes les installations, pour les services en mode mock qui appartiennent à un groupe.
- Écrire les situations demande le droit de gérer le groupe ; en activer une, seulement celui de le lire.
- La situation active est gardée en mémoire. Aucune ne l'est après un redémarrage de Mimicway, quand la configuration est remplacée, ou quand on renomme le groupe ou la situation elle-même.
- Un groupe a au plus 50 situations, et 500 règles dans l'ensemble. Un nom suit la règle de ceux des [scénarios](scenarios.md).
- Les [messages Kafka](kafka-messaging.md) reçoivent les réponses habituelles.
