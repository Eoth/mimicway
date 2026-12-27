[English](../en/api-description.md)

# Partir de la description d'une API

Quand l'API à simuler a déjà une description, ses mocks n'ont pas à être écrits à la main. Mimicway lit un document **OpenAPI 3** ou **Swagger 2**, en JSON ou en YAML, et en fait un service avec ses règles, que vous ajustez comme les autres.

## Créer le service

Sur l'écran d'accueil, **« Importer une API »** demande le document : choisissez son fichier, ou collez son texte et cliquez sur **« Lire le document »**.

La lecture ne crée rien. Elle montre un brouillon :

- **Les règles à créer**, une par opération et code de statut. Décochez celles dont vous n'avez pas besoin.
- **Ce qui n'a pas pu être repris** du document, quand il y a quelque chose à dire, avec l'endroit et la raison.
- **Le formulaire de tout nouveau service** : nom, groupe, cible. Le nom vient du titre du document, et la cible de l'adresse de son serveur quand elle est complète.

**« Ajouter »** crée le service. Sans cible, il est [purement mocké](services.md#service-purement-mocké-aucune-cible) ; avec une cible, il démarre en mode mock, et l'interrupteur de sa carte envoie ses requêtes à la vraie API.

![Un brouillon : les règles lues dans le document, et une remarque](screenshots/api-import-draft.png)

## Quelle réponse reçoit un appel

Une opération décrit souvent plusieurs réponses : `200`, `404`, `422`. Le premier code de succès répond par défaut. Pour en obtenir une autre, l'appelant la nomme dans l'en-tête `Prefer` :

```bash
curl localhost:7342/orders/orders/7                          # 200, une commande
curl -H 'Prefer: code=404' localhost:7342/orders/orders/7    # 404, l'erreur du document
```

Chacune est une règle ordinaire avec une condition sur `Prefer` : changez la condition pour choisir la réponse autrement, par exemple selon un identifiant.

Les adresses du mock reprennent les chemins du document (`/orders/{id}`), sans le chemin de son serveur (`/api/v3`) : l'adresse du mock remplace toute l'adresse du serveur.

## Ce que contiennent les réponses

- L'**exemple** du document, quand il en donne un.
- Sinon une valeur fabriquée depuis le **schéma** : ses types, bornes, listes de valeurs, formats et motifs sont respectés. Les dates, identifiants, noms, adresses électroniques ou villes sont des [données fictives](responses-and-templates.md), différentes à chaque appel.

Le texte du document n'est jamais exécuté : `{{…}}` dans un exemple est renvoyé tel qu'il est écrit.

## Ce qui n'est pas repris

- Une référence à un autre fichier ou à une autre adresse (`$ref: "./common.yaml#/Order"`) n'est pas suivie : Mimicway n'envoie rien à personne pendant un import. Rassemblez d'abord le document en un seul fichier ; la plupart des outils OpenAPI savent le faire.
- Un corps qui n'est pas du JSON et n'a pas d'exemple, comme un fichier PDF, reste vide.
- Quelques mots-clés d'un schéma (`not`, `if`, `patternProperties`…) ne sont pas lus : une remarque les nomme.
- Un document donne 1 000 règles au plus et pèse 2 Mio au plus. Au-delà, découpez-le. La lecture des plus gros prend jusqu'à 50 Mio de mémoire un court instant, un document à la fois.

Le même import se fait aussi [depuis un script](api-tour.md).
