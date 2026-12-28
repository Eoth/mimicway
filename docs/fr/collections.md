[English](../en/collections.md)

# Un service qui garde ce qu'on y crée

Beaucoup d'applications créent quelque chose puis le relisent : une commande, un client, un fichier. Une règle donne toujours la même réponse ; une **collection** garde les éléments en mémoire et répond comme le ferait le vrai service, sans qu'aucune règle soit écrite.

## Ajouter une collection

Dans le formulaire d'un service, ouvrez **« Collections (facultatif) »** et cliquez sur **« + Collection »** :

- **Chemin d'un élément**, comme `/orders/{id}`. Il finit par le nom du champ qui identifie un élément, entre accolades. La collection elle-même est à `/orders`.
- **Éléments au départ** : une liste JSON d'objets. Un élément sans identifiant en reçoit un.
- **Table de départ**, quand le service ou son groupe a des [tables de données](data-tables.md) : chaque ligne est un élément, dont les champs sont les colonnes, tous des textes. Une ligne dont l'identifiant est déjà pris, par un élément de la liste JSON ou par une autre ligne, ou contient une barre oblique, est écartée. La colonne qui identifie un élément porte le nom entre accolades.

![Les champs d'une collection : le chemin /orders/{id}, et deux commandes en liste JSON](screenshots/collections-form.png)

L'application peut alors appeler :

| Appel | Réponse |
|---|---|
| `GET /orders` | 200, tous les éléments, dans l'ordre de leur création |
| `POST /orders` | 201, l'élément créé avec son `id`, et son adresse dans `Location` ; 409 quand un élément a déjà cet `id` |
| `GET /orders/3` | 200, l'élément |
| `PUT /orders/3` | 200, l'élément remplacé ; son `id` reste |
| `PATCH /orders/3` | 200, l'élément avec les champs du corps modifiés, et ceux à `null` retirés ([RFC 7396](https://www.rfc-editor.org/rfc/rfc7396)) ; son `id` reste |
| `DELETE /orders/3` | 204 |

Un élément qui n'existe pas reçoit 404, un corps qui n'est pas un objet JSON 400, une autre méthode 405. Un nouvel identifiant est le nombre qui suit le plus grand qu'il y ait eu ; quand un identifiant est un texte, les nouveaux sont des UUID.

```bash
curl -i -X POST http://localhost:7342/shop/orders \
  -H 'Content-Type: application/json' -d '{"customer": "Linus"}'
curl http://localhost:7342/shop/orders/3
```

**Une règle répond d'abord.** Pour tester une erreur, ajoutez une [règle](matching-rules.md) sur le même chemin, `POST /orders` avec la réponse 503 par exemple : la collection répond à tous les appels qu'aucune règle ne prend.

Dans le fichier de la configuration, ou dans un export :

```json
"collections": [{ "path": "/orders/{id}", "items": [{ "id": 1, "customer": "Ada" }] }]
```

## Voir ce qu'elle contient, et recommencer

- **La page du service** dit combien d'éléments contient chaque collection. « Remettre les éléments du départ » oublie tout le reste.
- **Le [journal des requêtes](request-log.md)** dit ce que chaque appel a fait : `/orders/{id} : 3 créé`.
- **L'API** fait de même, avant chaque test par exemple :

```bash
curl http://localhost:7342/api/services/shop/collections
curl -X POST http://localhost:7342/api/services/shop/collections/reset
```

![La page d'un service dont la collection contient 3 éléments, avec les boutons pour compter à nouveau et pour remettre les éléments du départ](screenshots/collections-page.png)

## Prérequis et limites

- Aucun prérequis : disponible dans toute installation, pour les services en mode mock.
- Les éléments sont gardés en mémoire. Ceux du départ reviennent quand Mimicway redémarre, quand le service change (ses règles comprises), quand change une table de son groupe dont part une collection, et quand toute la configuration est remplacée. Ce que les appels créent n'est jamais écrit dans la configuration.
- Tous les clients d'un service partagent ses éléments : donnez à chaque série de tests qui tourne en même temps son propre service.
- Un élément pèse 1 Mio au plus, une collection 10 000 éléments et 10 Mio, toutes les collections d'une instance 128 Mio. Les exemples écrits dans les services imbriquent listes et objets sur 64 niveaux au plus, et en contiennent 50 000 pour toute la configuration. Ce dont part un service pèse au plus 20 Mio pour toutes ses collections, environ 256 octets par élément compris en plus de son JSON. Les éléments des listes JSON passent d'abord, puis les lignes des tables, qui pèsent plus lourd une fois devenues éléments, car elles redisent les noms des colonnes. Ce qui ne tient pas est écarté du départ, et la page du service dit combien. Au-delà, une création ou une modification reçoit 413 ou 507 et ne change rien. Les réponses que des clients n'ont pas encore lues pèsent au plus 24 Mio par service et 48 Mio ensemble : au-delà, un appel reçoit 503 avec `Retry-After`.
- Une liste contient tous les éléments : ni page, ni filtre, ni tri.
- Le chemin a au plus 200 octets (une lettre accentuée en prend deux) et un seul paramètre, le dernier : `/customers/{customer}/orders/{id}` est refusé. Un identifiant est un nombre entier, ou un texte sans barre oblique.
