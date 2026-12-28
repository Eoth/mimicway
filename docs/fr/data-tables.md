[English](../en/data-tables.md)

# Répondre à partir d'une table de données de test

Les données de test sont souvent dans un tableur : vingt clients, leur statut, leur solde. Avec une **table de données**, une seule règle répond pour tous, sans script : elle trouve la ligne dont la requête demande la valeur.

## Ajouter la table au service

Dans le formulaire du service, ouvrez **« Tables de données (facultatif) »** et cliquez sur **« + Table »**. Donnez un nom à la table, puis collez les cellules copiées depuis le tableur, ou le texte d'un fichier CSV. La première ligne nomme les colonnes.

![La table d'un service : son nom, customers, et ses lignes, dont la première nomme les colonnes id, name, status et balance](screenshots/tables-form.png)

Le séparateur est trouvé tout seul : tabulation, point-virgule ou virgule. Une cellule entre guillemets droits peut contenir chacun d'eux, ou un saut de ligne.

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
- Les tables font partie du service, donc du fichier de configuration, de ses exports et de ses sauvegardes. Utilisez des données de test, jamais de vrais clients.
- Chaque cellule est un texte, comparé tel qu'il est écrit : `7` n'est pas `07`, `Ada` n'est pas `ada`. Quand deux lignes contiennent la valeur, la première répond.
- Une règle qui lit plusieurs tables répond avec la ligne de sa première condition sur une table qui est remplie.
- Un service a au plus 20 tables, de 50 colonnes et 10 000 lignes chacune, et 1 Mio pour toutes.
- Les règles Kafka ne lisent aucune table : une règle avec une telle condition ne répond jamais à un message.
- Un rapport de problème contient la règle et la requête, jamais la table : rejoué ailleurs, la condition sur la table est marquée « Invérifiable ».
