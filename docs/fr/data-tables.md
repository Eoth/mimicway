[English](../en/data-tables.md)

# Répondre à partir d'une table de données de test

Les données de test sont souvent dans un tableur : vingt clients, leur statut, leur solde. Avec une **table de données**, une seule règle répond pour tous, sans script : elle trouve la ligne dont la requête demande la valeur.

## Ajouter la table au service

Dans le formulaire du service, ouvrez **« Tables de données (facultatif) »** et cliquez sur **« + Table »**. Donnez un nom à la table, puis ouvrez un fichier CSV, ou collez les cellules copiées depuis le tableur. La première ligne nomme les colonnes. Le séparateur est trouvé tout seul : tabulation, point-virgule ou virgule.

Les lignes s'affichent alors dans une grille, 50 à la fois, où chaque cellule se corrige :

![La table d'un service : son nom, customers, et la grille de ses lignes, avec les colonnes id, name, status et balance](screenshots/tables-form.png)

- **Chercher dans les lignes** garde les lignes dont une cellule contient un texte.
- **Entrée**, ou les flèches haut et bas, va de ligne en ligne ; Tab va de cellule en cellule. Page précédente et Page suivante vont 50 lignes plus loin. Alt + Entrée commence une nouvelle ligne dans une cellule.
- Des cellules copiées depuis un tableur se **collent** à partir de la cellule où vous êtes, avec les lignes et les colonnes qu'il leur faut.
- **Enregistrer en fichier CSV** rend la table à un tableur. Une cellule qui commence par `=`, `+`, `-` ou `@` y est écrite après une apostrophe, pour que le tableur ne l'exécute pas ; rouvert ici, le fichier rend la cellule telle qu'elle était.

Les fichiers sont lus et écrits dans le navigateur. Rien ne change dans le service tant qu'il n'est pas enregistré. Une table ou une colonne que lit la condition d'une règle et qui n'est plus là est signalée sous les tables : cette condition ne serait jamais vraie. Un `{{row.name}}` dont la colonne a disparu n'est pas signalé : il donne un texte vide.

## La partager dans un groupe

Plusieurs services qui connaissent les mêmes clients lisent une seule table : mettez-la dans leur [groupe](groups.md). Dans l'écran **« Groupes »**, **« Gérer »** ouvre le groupe, avec les mêmes **« Tables de données (facultatif) »** ; **« Enregistrer les tables »** les change pour tous ses services à la fois.

Un service lit ses tables et celles de son groupe. Quand les deux ont une table du même nom, il lit la sienne.

## La lire depuis une règle

Ajoutez une [règle](matching-rules.md) sur `GET /customers/{id}`, avec une condition :

- **Source** : ce que dit la requête, ici le paramètre de chemin `id`. Ce peut être aussi un paramètre de l'URL, un en-tête, ou un champ du corps.
- **Opérateur** : **« Est dans une table du service »**.
- **Table et colonne** : la colonne où chercher, ici `id` de `customers`.

![La condition d'une règle : le paramètre de chemin id est dans la table customers, colonne id](screenshots/tables-condition.png)

Dans la réponse, `{{row.<colonne>}}` est la cellule de la ligne trouvée :

```json
{ "id": {{path.id}}, "name": {{row.name | json_value}}, "balance": {{row.balance}} }
```

**Quand aucune ligne ne correspond**, la règle ne répond pas, et les suivantes sont essayées : ajoutez-en une sur le même chemin, sans condition, qui répond 404. Placez-la après.

Dans le fichier de configuration, ou dans un export :

```json
"tables": [{ "name": "customers", "columns": ["id", "name"], "rows": [["1", "Ada"], ["2", "Grace"]] }]
```

## Prérequis et limites

- Aucun prérequis : disponible dans toutes les installations, pour les services en mode simulé.
- Les tables font partie du service ou du groupe, donc du fichier de configuration, de ses exports et de ses sauvegardes. Utilisez des données de test, jamais de vrais clients.
- Chaque cellule est un texte, comparé tel qu'il est écrit : `7` n'est pas `07`, `Ada` n'est pas `ada`. Quand deux lignes contiennent la valeur, la première répond.
- Une règle qui lit plusieurs tables répond avec la ligne de sa première condition sur une table qui est remplie.
- Un service, ou un groupe, a au plus 20 tables, de 50 colonnes et 10 000 lignes chacune, et 1 Mio de texte pour toutes. Le fichier de configuration a sa propre limite, pour tous les services : 2 Mio (`MAX_CONFIG_BYTES`), où chaque cellule prend une dizaine d'octets de plus que son texte. Une table de 10 000 lignes et 10 colonnes en prend l'essentiel.
- Les règles Kafka ne lisent aucune table : pour un message, une telle condition n'est jamais vraie.
- Un rapport de problème contient la règle et la requête, jamais la table : rejoué ailleurs, la condition sur la table est marquée « Invérifiable ».
