[English](../en/record-and-replay.md)

# Enregistrer et rejouer

Utilisez votre application une fois à travers Mimicway pendant que le vrai service répond, puis travaillez sans ce service : Mimicway donne les mêmes réponses aux mêmes requêtes. L'enregistrement sert à prendre une copie en une fois ; pour construire quelques règles générales et juger chacune, préférez l'[observation de trafic](traffic-observation.md).

![Le panneau « Enregistrer et rejouer » pendant un enregistrement, avec les règles qu'il deviendrait](screenshots/recording-panel.png)

## Enregistrer une session

1. Ouvrez un service **en mode proxy** et cliquez sur **« Enregistrer ce service »** dans le panneau « Enregistrer et rejouer ».
2. Utilisez votre application, ou lancez vos tests, avec l'adresse du service dans Mimicway. L'application reçoit les réponses du vrai service comme d'habitude.
3. Cliquez sur **« Actualiser l'enregistrement »** : le panneau liste les règles que l'enregistrement deviendrait, les appels laissés de côté et pourquoi, et dit quand une requête a reçu plusieurs réponses.
4. Cliquez sur **« Enregistrer et répondre avec »**. Les règles sont enregistrées et le service passe en mode mock : le vrai service peut être arrêté. **« Enregistrer seulement les règles »** laisse le service en mode proxy.

Si le service a déjà des règles, choisissez si elles restent en premier ou si elles sont remplacées. Une sauvegarde est faite avant le changement, comme toujours (voir [Sauvegardes](backups-and-restore.md)). **« Abandonner l'enregistrement »** oublie tout et ne change rien.

## Ce que demande une règle enregistrée

Chaque requête distincte devient une règle sur son chemin exact, avec une condition par valeur qu'elle portait (24 au plus) : paramètres de la query, champs d'un corps JSON, XML ou de formulaire, opération SOAP ; le corps entier quand ses champs n'en disent pas tout (une liste, un texte simple). Une requête qui diffère d'une valeur ne reçoit aucune réponse enregistrée, plutôt qu'une réponse fausse.

Une valeur n'est laissée de côté que si l'enregistrement montre qu'elle ne change rien : au moins trois requêtes qui diffèrent par elle, toutes avec la même réponse. Si votre application envoie une date ou un identifiant aléatoire à chaque appel, enregistrez trois fois la même action, et ce champ est ignoré quand on rejoue. Le nombre de requêtes demandé est le réglage `TRAFFIC_OBSERVATION_MIN_SAMPLES`.

Ces règles sont des règles ordinaires : ouvrez-les, modifiez-les, réordonnez-les ou supprimez-les à votre guise.

## Ce qui n'est pas enregistré

| Laissé de côté | Pourquoi |
|---|---|
| Les images, les archives, toute réponse qui n'est pas du texte UTF-8 | Une règle contient du texte. |
| Une réponse compressée alors que Mimicway la demandait en clair | Elle n'a pas pu être lue. |
| Une partie de document (`206`), ou « rien n'a changé » (`304`) | Ce n'est pas la réponse entière. |
| Un renvoi vers la même adresse avec ou sans sa barre finale | Une règle répond de la même façon aux deux adresses : l'application tournerait en rond. |
| Un appel coupé avant la fin, ou resté sans réponse | Il n'y a rien à rejouer. |
| Au-delà de 1 000 requêtes distinctes ou de 2 Mo pour un enregistrement, ou de 8 Mo pour tous les enregistrements ensemble | Un enregistrement est gardé en mémoire, puis dans le fichier de configuration. |

Le panneau compte ces appels par raison ; l'application a quand même reçu sa réponse. Il dit aussi à l'avance quand la configuration n'a plus la place pour les règles (voir les [limites](security.md#qui-reçoit-quelle-confiance)).

- Quand une requête a reçu plusieurs réponses, la dernière qui a pu être enregistrée est gardée : un enregistrement ne rejoue pas une séquence. D'un paramètre envoyé plusieurs fois, seule la dernière valeur est lue.
- Pendant l'enregistrement d'un service, Mimicway demande au vrai service des réponses non compressées, et lit les documents sans « seulement si cela a changé ».
- L'adresse d'un backend devant lequel se trouve un service de Mimicway est remplacée par celle de ce service dans les réponses enregistrées, comme dans les [règles suggérées](traffic-observation.md#suivre-les-services-quune-réponse-désigne) ; le panneau dit où.
- L'enregistrement et l'[observation automatique](traffic-observation.md#faire-passer-lapplication-par-mimicway-mode-automatique) s'excluent sur un même service.
- Un enregistrement est oublié quand Mimicway redémarre, ou quand le service est renommé, changé de groupe ou supprimé.

## Mots de passe et données personnelles

Enregistrez avec des **données de test**. Les en-têtes d'identification habituels des requêtes ne sont pas lus, et un champ de la query ou du corps nommé comme un mot de passe ou un jeton est demandé présent, quelle que soit sa valeur : des requêtes qui ne diffèrent que par lui reçoivent la même réponse, et le panneau dit combien. Mimicway reconnaît ces champs à leurs noms habituels : **relisez les règles que le panneau affiche avant de les enregistrer**, car un secret placé sous un nom à vous est écrit comme n'importe quelle valeur. Un jeton **dans le chemin** d'une adresse aussi. **Ce que contiennent les réponses est gardé tel quel**, jeton ou nom d'un client compris, dans le fichier de configuration et ses sauvegardes.

## Depuis un script

```bash
curl -X POST http://localhost:7342/api/services/orders/recording        # commencer
curl http://localhost:7342/api/services/orders/recording                # ce qu'il contient, les règles qu'il deviendrait
curl -X POST http://localhost:7342/api/services/orders/recording/save \
  -H 'Content-Type: application/json' -d '{"replace": true, "mock": true}'
curl -X DELETE http://localhost:7342/api/services/orders/recording      # ou l'oublier
```

Pour un service d'un groupe, l'adresse est `/api/groups/{groupe}/services/{nom}/recording`. La conception est expliquée dans la [décision 5](../../decisions/0005-a-recording-says-what-the-requests-said.md).
