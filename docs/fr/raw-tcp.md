[English](../en/raw-tcp.md)

# Mocks TCP bruts (optionnels)

Au-delà des requêtes HTTP, Mimicway peut aussi remplacer un serveur qui parle un **protocole binaire simple** directement sur TCP : le signal de vie d'un terminal de paiement, une poignée de main fixe. Cette fonctionnalité est **optionnelle** et ne fait pas partie de toutes les versions de Mimicway.

## Est-elle disponible sur votre instance ?

**« Mock TCP »** n'apparaît dans la barre de navigation que si le binaire Mimicway en service a été compilé avec elle (`cargo build --release --features tcp-mock`). S'il manque, la fonctionnalité ne fait simplement pas partie de votre installation : ce n'est pas une erreur.

## Fonctionnement

Chaque mock TCP écoute sur **un port à lui**, sur la même interface que Mimicway lui-même (`BIND_ADDRESS`). Un client se connecte, envoie **un message**, reçoit **une réponse fixe**, et la connexion se ferme. La liste dit si chaque mock est à l'écoute ; quand il ne l'est pas, le port est le plus souvent pris par un autre programme.

![La liste des mocks TCP, avec un mock à l'écoute sur le port 9000](screenshots/tcp-mock-list.png)

## Créer un mock

Ouvrez **« Mock TCP »**, puis **« + Ajouter un service »** : un nom, un port et des règles. Le port 0 laisse le système en choisir un libre, affiché dans la liste ; il peut changer chaque fois qu'un mock TCP est créé, modifié ou supprimé, ou que Mimicway redémarre.

![Le formulaire d'un mock TCP, avec une règle qui répond PONG à PING](screenshots/tcp-mock-form.png)

Les règles sont essayées de haut en bas, et **la première qui correspond l'emporte** :

| Condition | Le message |
|---|---|
| **Commence par** | débute exactement par ce texte, ou par ces octets écrits en hexadécimal. |
| **Expression régulière (sur les octets)** | correspond à une expression régulière, appliquée à ses octets bruts. |
| **N'importe quoi (règle de repli)** | est toujours accepté : à placer en dernier, pour ce qu'aucune autre règle n'a pris. |

La réponse se saisit en texte, ou en hexadécimal pour un protocole binaire. Une réponse vide, ou un message auquel aucune règle ne correspond, ferme la connexion sans rien envoyer.

Pour essayer le mock ci-dessus depuis un terminal (Ctrl+C si votre version de `nc` reste ouverte) :

```bash
printf 'PING' | nc 127.0.0.1 9000   # répond PONG
```

## Limites

- **Un message par connexion.** LDAP, SMTP et tout protocole qui échange plusieurs messages sur une même connexion ne peuvent pas être simulés ainsi.
- **Pas de relais** : un mock TCP ne se connecte jamais à un vrai serveur, et ce trafic n'est pas dans le [journal des requêtes](request-log.md).
- Enregistrer, ajouter ou supprimer un mock TCP relance l'écoute de tous ; les services HTTP ne sont pas touchés.
- Un message est lu jusqu'à `TCP_MOCK_MAX_MESSAGE_SIZE` (16 Kio par défaut), et un client qui n'envoie rien est déconnecté au bout de 5 secondes.
- Les mocks TCP sont gardés dans un fichier à part, `tcp-config.yaml` : [l'export, la réinitialisation](administration.md) et les [sauvegardes](backups-and-restore.md) de la configuration ne les prennent pas.
- Avec l'[authentification](authentication.md), seuls les super-admins voient et changent les mocks TCP. Les ports eux-mêmes ne demandent aucune identification : qui les atteint reçoit la réponse.
