[English](../en/audit-log.md)

# Qui a modifié quoi : le journal des modifications

Mimicway note chaque modification de ses mocks : qui l'a faite, quand, et les lignes qui changent. Sur une instance partagée par une équipe, c'est la réponse à « ça marchait hier ».

## Le lire dans l'interface

Ouvrez **Configuration**, puis **Modifications**. La dernière modification est en premier ; ouvrez-en une pour voir les lignes parties (`-`) et celles arrivées (`+`), dans le texte que le fichier de configuration a pour ce service ou ce groupe.

![La liste des modifications, l'une ouverte sur les lignes qui changent](screenshots/audit-log.png)

L'auteur est la personne connectée, ou le [jeton d'API](authentication.md#jetons-dapi) d'un script. Sans authentification, le serveur ne connaît personne : le journal dit quand même ce qui a changé, et quand, et tout le monde compte pour un seul auteur.

## Ce qui est noté

- Chaque service, groupe et jeton d'API créé, modifié ou supprimé, et chaque [service TCP](raw-tcp.md). Un import ou une réinitialisation complète fait une seule entrée, avec tout ce qui a changé.
- Ce que l'[observation automatique](traffic-observation.md) crée d'elle-même, au nom de la personne qui l'a activée.
- Ce qui change dans les fichiers de [`MOCKS_DIR`](mocks-as-files.md), au nom de Mimicway : c'est au dépôt de dire qui les a modifiés. Quand quelqu'un les fait relire (`POST /api/config/reload`), au nom de cette personne.

Ce que les appels aux services font bouger (un état, les éléments d'une collection) n'est pas une modification des mocks, pas plus que l'activation de l'observation ou d'un enregistrement.

## Le garder ailleurs

**Exporter le journal** l'enregistre en entier, un objet JSON par ligne, le plus ancien en premier (une ligne que l'arrêt du serveur a coupée en deux y est telle quelle). Un script fait de même avec un jeton d'administration :

```bash
curl -H "Authorization: Bearer $TOKEN" https://mimicway.example.com/api/audit/export > audit.jsonl
```

Une ligne se lit ainsi :

```json
{"seq":42,"at":"2027-01-02T10:15:04.120Z","who":{"kind":"user","name":"marie"},"via":"PUT /api/groups/team-a/services/users","changes":[{"kind":"service","group":"team-a","name":"users","did":"changed","diff":"@@ -7,4 +7,5 @@\n   action: mock\n   conditions: {}\n   response:\n+    status: 503\n     body: []\n"}]}
```

`did` vaut `created` (créé), `changed` (modifié) ou `removed` (supprimé) ; `was` contient l'ancien nom de ce qui en a changé, `cut` dit que les lignes s'arrêtent avant la fin, `more` combien de modifications n'ont pas tenu dans l'entrée, `reordered` que l'ordre des services ou des groupes a changé, et `missed` combien d'entrées le disque a refusées juste avant. Tant que personne ne touche à ses fichiers, un numéro (`seq`) n'est jamais donné deux fois : s'il en manque un entre deux autres, c'est qu'une entrée a disparu.

## Prérequis et limites

- Toujours actif. Le journal est réservé aux **super-admins** quand l'[authentification](authentication.md) est activée, et ouvert à tous sans elle, comme le reste de l'interface dans ce mode.
- Il est dans `audit/`, dans le répertoire de données, et prend au plus 4 Mio (`AUDIT_MAX_BYTES`) : les entrées les plus anciennes partent en premier. `0` n'en garde aucune, et moins de 64 Kio compte pour 64 Kio. Pour le garder plus longtemps, exportez-le régulièrement.
- Une modification très longue est coupée, et l'entrée le dit.
- Chaque modification a son entrée. Chaque auteur peut prendre 512 Kio du journal, qui reviennent en une heure ; au-delà, ses entrées sont courtes : ce qui a changé, sans les lignes. Le journal a la place de quelques milliers de modifications ordinaires, de bien moins de grandes. Un script qui modifie les mocks sans s'arrêter peut en chasser toutes les plus anciennes en quelques minutes, et laisse son nom à leur place : exportez le journal quand il doit durer. Ce que l'observation automatique écrit compte pour la personne qui l'a activée.
- Il contient ce que les mocks contenaient : un mot de passe écrit dans un mock reste dans le journal après avoir quitté le mock. Changez ce mot de passe.
- Une modification faite à la main dans `mock-config.yaml` ou dans les fichiers de `MOCKS_DIR` pendant que Mimicway est arrêté n'est pas vue. Qui peut écrire dans le répertoire de données peut aussi modifier le journal.
- Si le disque refuse une entrée, la modification est faite quand même : `GET /api/health` le dit (`write_queue.last_audit_error`), et l'entrée suivante, si le serveur n'a pas été arrêté avant, dit combien il en manque.
