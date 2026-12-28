[English](../en/mocks-as-files.md)

# Des mocks écrits dans des fichiers

Des mocks peuvent vivre dans le dépôt de l'application, relus et versionnés avec elle, et être les mêmes dans chaque environnement. Mimicway les lit alors dans un dossier, suit ses changements, et n'en change rien lui-même.

## Démarrer

Donnez le dossier dans `MOCKS_DIR` :

```sh
MOCKS_DIR=./mocks ./mimicway
```

Chaque fichier `.yaml`, `.yml` ou `.json` qu'il contient décrit un service, un groupe, ou une configuration entière, telle que la donne **Exporter**. Les noms des fichiers et leurs dossiers sont libres : un nom qui commence par un point est ignoré, comme toute autre sorte de fichier.

Un service, `mocks/orders.yaml` :

```yaml
name: orders
group_name: shop
is_mocked: true
rules:
  - name: An order
    method: GET
    sub_path: /orders/{id}
    response:
      headers:
        - { name: Content-Type, value: application/json }
      body:
        - type: Template
          template: '{"id": "{{path.id}}", "status": "paid"}'
```

Son groupe, `mocks/shop.yaml`, dont le code est la première partie de l'adresse de ses services (`/shop1/orders/orders/42`) :

```yaml
name: shop
code: shop1
```

Ce qu'un fichier ne dit pas a sa valeur habituelle : `listen_path`, la cible d'un service qui ne fait que répondre lui-même, `status: 200`, aucune condition. Un texte qui se lit comme un nombre ou comme une date prend des guillemets : `value: '42'`. Le plus simple pour un premier fichier est de créer le mock dans l'interface d'une instance sans `MOCKS_DIR`, puis de l'exporter.

Les [fichiers avec lesquels les règles répondent](responses-and-templates.md#une-réponse-qui-est-un-fichier--pdf-image-archive) viennent avec un export, ou se trouvent sous n'importe quel nom dans le dossier `files` à la racine des mocks : une règle en trouve un par son SHA-256 (`sha256sum invoice.pdf`).

## Ce qui change quand les mocks sont des fichiers

- **Les fichiers sont relus quand l'un d'eux change**, qu'il soit enregistré, extrait par Git, ou remplacé derrière un lien, comme Kubernetes le fait pour un ConfigMap et git-sync pour une révision. Ce qui n'a pas changé garde son [état](service-state.md), ses [collections](collections.md) et sa place dans le journal des requêtes.
- **Tout ou rien.** Quand un fichier est faux, les mocks restent ceux de la dernière lecture réussie : le journal et l'interface disent quel fichier, et pourquoi. Un serveur qui démarre sur des fichiers faux s'arrête aussitôt et dit la même chose.
- **Une clé que rien ne lit est refusée**, avec sa place, comme dans `Unknown key: rules[0].methd.` : mal écrite, elle serait sinon abandonnée en silence.
- **L'interface et l'API ne changent aucun mock** : un changement reçoit un 409 qui le dit. La lecture, le test d'une règle, le journal des requêtes, les [vérifications](verify-calls.md), la remise à zéro entre deux tests, les états et les situations fonctionnent comme d'habitude. L'observation et l'enregistrement d'un service aussi, sauf pour sauver ce qu'ils proposent, et sauf le mode automatique.
- La configuration gardée dans `DATA_PATH` n'est ni lue ni changée : sans `MOCKS_DIR`, elle revient telle quelle. Les [jetons d'API](authentication.md#jetons-dapi) gardent les groupes qu'ils ont reçus, par leur seul nom : un jeton ouvre de nouveau un groupe parti puis revenu, et n'ouvre rien d'un groupe qui a changé de nom. Démarré sans `MOCKS_DIR`, Mimicway retire des jetons les groupes que seuls les fichiers avaient. `DATA_PATH` contient toujours les jetons d'API et les fichiers avec lesquels les règles répondent. Les mocks TCP bruts y ont leur propre fichier, que l'interface change toujours.

## Vérifier les fichiers en CI

```sh
mimicway validate mocks
```

La commande lit le dossier comme le fait le serveur, ne démarre rien et ne se connecte nulle part. Elle sort avec 0 quand le serveur le chargerait, sinon avec 1 et une ligne par problème, dans les mots de l'interface :

```text
orders.yaml: The rule name is required.
team/pay.yaml: A service named "pay" already exists in this group.
```

## La complétion dans l'éditeur

`mimicway schema` affiche le JSON Schema de ces fichiers. Gardé à côté des mocks, sous un nom qui finit par `.schema.json` et n'est donc pas lu comme un mock, il donne à un éditeur leurs clés, leurs valeurs et leurs erreurs :

```sh
mimicway schema > mocks/mimicway.schema.json
```

Un fichier JSON le nomme par `"$schema": "./mimicway.schema.json"`. Pour l'extension YAML de Visual Studio Code, la première ligne d'un fichier le nomme :

```yaml
# yaml-language-server: $schema=./mimicway.schema.json
```

## Prérequis et limites

- Aucun prérequis : disponible dans toute installation. Sans `MOCKS_DIR`, rien ne change.
- Un changement est vu quand le système le dit. Il ne le dit pas pour un fichier changé sur une autre machine d'un système de fichiers en réseau, ni dans certains dossiers partagés de Docker Desktop. Un système a aussi un nombre de fichiers qu'il peut surveiller, qu'un éditeur ouvert sur un grand projet peut prendre : l'interface dit alors que les changements ne sont pas vus. Dans ces cas, `POST /api/config/reload` (super-admin), ou le bouton de l'interface, relit les fichiers ; il répond 204, ou 400 avec les problèmes.
- Un lien vers un fichier est suivi, ainsi que ce à quoi il mène ; un lien vers un dossier ne l'est pas, sauf sur le chemin de `MOCKS_DIR` et pour `files`. `DATA_PATH` est ignoré quand il se trouve sous les mocks. Les dossiers s'imbriquent sur 16 niveaux, un fichier de mocks fait au plus 64 Mio, et un fichier avec lequel une règle répond 10 Mio, `MAX_FILES_BYTES` pour tous.
- Avec l'[authentification](authentication.md), les administrateurs et les membres d'un groupe sont ceux que nomme son fichier.
- Un changement des fichiers n'est pas comparé à `PROXY_ALLOWED_TARGETS` : un appel vers une cible hors de la liste est refusé quand il est fait.
