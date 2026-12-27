[English](../en/api-description.md)

# Partir de la description d'une API

Quand l'API à simuler a déjà une description, ses mocks n'ont pas à être écrits à la main. Mimicway lit un document **OpenAPI 3** ou **Swagger 2**, en JSON ou en YAML, ou le **WSDL 1.1** d'un [service SOAP](#services-soap-depuis-leur-wsdl), et en fait un service avec ses règles, que vous ajustez comme les autres.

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

## Services SOAP, depuis leur WSDL

Un WSDL se lit sur le même écran, et devient une règle par opération. Quand il importe d'autres fichiers (`.xsd`, ou un autre `.wsdl`), choisissez-les tous d'un coup dans le champ du fichier : ceux qui manquent sont nommés parmi les remarques, et rien n'est téléchargé.

- Une requête SOAP 1.1 se reconnaît à son `SOAPAction` et à l'élément qui ouvre son corps ; une requête SOAP 1.2, à son type de contenu et au même élément. Une opération offerte dans les deux versions a une règle pour chacune.
- La réponse est une enveloppe entière, écrite depuis les schémas du document et valide pour eux. Une opération qui ne répond rien reçoit un `202`.
- L'adresse du mock remplace celle du service, quel que soit son chemin : `http://localhost:7342/customers` pour un service nommé `customers`. Les fichiers de l'import sont aussi des règles : `?wsdl` donne le WSDL et `?xsd=<fichier>` les autres, avec les adresses du mock à la place de celles qu'ils portaient, pour qu'un client qui charge son WSDL au démarrage n'ait besoin d'aucun vrai service. Laissez ces règles de côté pour envoyer plutôt `?wsdl` au vrai service.
- Une erreur que l'opération déclare (`wsdl:fault`) est rendue quand la requête la demande par son nom, avec l'en-tête `Prefer: fault=NoSuchCustomerException` : un `500` avec l'erreur et son détail. Un en-tête ne porte pas d'accent : écrivez un tel nom encodé (`M%C3%A9tier`).

```bash
curl localhost:7342/customers -H 'Content-Type: text/xml' -H 'SOAPAction: ""' -d '
<e:Envelope xmlns:e="http://schemas.xmlsoap.org/soap/envelope/"><e:Body>
  <c:getCustomersByName xmlns:c="http://customerservice.example.com/"/>
</e:Body></e:Envelope>'
```

## Ce que contiennent les réponses

- L'**exemple** du document, quand il en donne un.
- Sinon une valeur fabriquée depuis le **schéma** : ses types, bornes, listes de valeurs, formats et motifs sont respectés. Les dates, identifiants, noms, adresses électroniques ou villes sont des [données fictives](responses-and-templates.md), différentes à chaque appel.

Le texte du document n'est jamais exécuté : `{{…}}` dans un exemple est renvoyé tel qu'il est écrit.

## Ce qui n'est pas repris

- Une référence à un autre fichier ou à une autre adresse (`$ref: "./common.yaml#/Order"`) n'est pas suivie : Mimicway n'envoie rien à personne pendant un import. Rassemblez d'abord le document en un seul fichier ; la plupart des outils OpenAPI savent le faire.
- Un corps qui n'est pas du JSON et n'a pas d'exemple, comme un fichier PDF, reste vide.
- Dans un WSDL : une adresse WS-Addressing (`wsa:Address`), qui reste telle quelle, une erreur (`fault`) dont le message ne contient aucun élément, les bindings qui n'utilisent pas SOAP ou qu'aucun service ne propose, une opération dont rien ne distingue les requêtes des autres, et ce qu'un schéma laisse ouvert à n'importe quel élément. L'ancien encodage SOAP (`use="encoded"`) est écrit sans le type de chaque valeur.
- Quelques mots-clés d'un schéma (`not`, `if`, `patternProperties`…) ne sont pas lus : une remarque les nomme.
- Les fichiers d'un WSDL sont laissés de côté au-delà de 512 Kio dans la configuration, et les erreurs au-delà de 256 Kio ou de 500 règles en tout : une remarque le dit.
- Un import donne 1 000 règles au plus et pèse 2 Mio au plus, tous fichiers compris. Au-delà, découpez-le. La lecture des plus gros prend jusqu'à 50 Mio de mémoire un court instant, un document à la fois.

Le même import se fait aussi [depuis un script](api-tour.md).
