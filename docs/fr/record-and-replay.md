[English](../en/record-and-replay.md)

# Enregistrer et rejouer

Utilisez votre application une fois à travers Mimicway pendant que le vrai service répond, puis travaillez sans ce service : Mimicway donne les mêmes réponses aux mêmes requêtes. L'enregistrement sert à prendre une copie en une fois ; pour construire quelques règles générales et juger chacune, préférez l'[observation de trafic](traffic-observation.md).

![Le panneau « Enregistrer et rejouer » pendant un enregistrement, avec les règles qu'il deviendrait et les champs qu'il remplace](screenshots/recording-panel.png)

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

Ce que Mimicway reconnaît n'est jamais écrit, ni dans les règles ni dans leurs sauvegardes :

| Reconnu | Comment |
|---|---|
| Adresses e-mail, IBAN, numéros de téléphone écrits `+33 6…` ou `06 12 34 56 78` | partout dans une réponse, liens compris, à leur forme |
| Cartes de paiement, identifiants nationaux (France, Royaume-Uni, Espagne, Italie, États-Unis) | une valeur entière, à sa forme et à son chiffre de contrôle |
| Prénoms, noms, noms complets, rues, villes, codes postaux, dates de naissance, autres numéros de téléphone et identifiants | au nom de leur champ, en anglais, français, allemand, espagnol et italien (`lastName`, `date_naissance`) |
| Mots de passe et jetons | à leur forme (`Bearer …`, un JWT), ou au nom de leur champ ; dans une réponse, seulement une valeur d'un seul mot avec un chiffre (`"password": "required"` est un message) |

Dans une réponse, une telle valeur laisse la place à [des données factices qui reviennent identiques](responses-and-templates.md#des-données-factices-qui-reviennent-identiques), dans le pays du service : le même client a le même nom, la même adresse et le même téléphone dans toutes les réponses de l'enregistrement. Un jeton, un numéro de carte, une date de naissance en deviennent d'autres de même longueur. Tous les autres octets de la réponse sont gardés. Dans une requête, une règle demande la forme de la valeur, pas la valeur : n'importe quelle adresse e-mail obtient la réponse enregistrée pour une autre. Deux requêtes qui ne diffèrent que par là reçoivent la dernière réponse, et le panneau les compte.

Ce qui n'est **pas** reconnu, et s'écrit tel quel :

- un nom dans une phrase (« Chère Mme Dupont ») ou dans une image ; dans un chemin, un nom de famille que l'enregistrement contient aussi dans un champ à lui est reconnu, un prénom ne l'est pas ;
- un champ dont le nom ne dit rien, ou le dit dans une autre langue ; un simple `name` sans rien à côté qui désigne une personne ;
- un nom de compte, un numéro de client : ils sont gardés, puisque les requêtes suivantes s'en servent ;
- tout corps qui n'est ni du JSON, ni du XML, ni du HTML, ni un formulaire, sauf les formes de la première ligne du tableau.

Le panneau montre sous **« Ce qui est remplacé »** chaque champ remplacé, avec le genre donné à ses valeurs, jamais une valeur. **« Garder tel quel »** laisse un champ en l'état (une gamme de produits nommée `street`), et **« Remplacer ce champ »** ajoute un champ que Mimicway a manqué, sous son nom : `pseudo`, par un prénom. Un choix vaut pour tous les champs de ce nom dans l'enregistrement, et s'oublie avec lui. Un nom en plusieurs parties s'écrit comme les règles le montrent (`user.pseudo`, `filter[pseudo]`). Un identifiant de connexion dans une requête n'est jamais écrit, ni dans une condition ni dans un chemin, quel que soit le choix.

Donc **lisez les règles que le panneau montre avant de les sauver**, et enregistrez avec des **données de test** chaque fois que possible. Une application qui lit ce que contient son jeton (les champs d'un JWT) ne le peut plus : gardez ce champ tel quel, ou écrivez un jeton à la main dans la règle.

## Depuis un script

```bash
curl -X POST http://localhost:7342/api/services/orders/recording        # commencer
curl http://localhost:7342/api/services/orders/recording                # ce qu'il contient, les règles qu'il deviendrait
curl -X PUT http://localhost:7342/api/services/orders/recording/fields \
  -H 'Content-Type: application/json' -d '{"field": "pseudo", "as": "first_name"}'   # ou "kept" (gardé), ou "detected"
curl -X POST http://localhost:7342/api/services/orders/recording/save \
  -H 'Content-Type: application/json' -d '{"replace": true, "mock": true}'
curl -X DELETE http://localhost:7342/api/services/orders/recording      # ou l'oublier
```

Pour un service d'un groupe, l'adresse est `/api/groups/{groupe}/services/{nom}/recording`. La conception est expliquée dans la [décision 5](../../decisions/0005-a-recording-says-what-the-requests-said.md), ce qui est remplacé et comment dans la [décision 6](../../decisions/0006-personal-values-are-replaced-where-they-stand.md).
