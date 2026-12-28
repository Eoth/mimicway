[English](../en/authentication.md)

# Authentification

Par défaut, Mimicway est **ouvert à toute personne** qui peut l'atteindre : n'importe qui peut tout voir et tout modifier, sans se connecter. Cela convient au poste d'un développeur ou à un environnement de test fermé, et c'est pourquoi le binaire n'écoute par défaut que sur la machine locale. L'authentification peut être **activée** au besoin, par exemple pour un environnement partagé entre plusieurs équipes.

## Fonctionnement une fois activée

Avec l'authentification activée, Mimicway s'appuie sur **Keycloak** (un serveur d'identité que votre organisation exploite peut-être déjà) pour vérifier les identités : un écran de connexion apparaît, et l'accès dépend ensuite de l'utilisateur connecté.

![L'écran de connexion affiché quand l'authentification est activée](screenshots/authentication-login-screen.png)

Les droits d'accès dépendent alors :

- De l'appartenance de l'utilisateur aux [groupes de services](groups.md) : les administrateurs d'un groupe gèrent le groupe et ses services, les membres travaillent sur ses services.
- D'une liste de **super-admins**, qui peuvent tout faire, y compris les actions sensibles (réinitialisation complète, restauration de sauvegardes, services hors groupe, mocks TCP bruts, journal et simulateur des messages Kafka).

Les droits exacts de chaque point d'accès sont listés dans le [guide du relecteur](../../REVIEWING.md#authorization-matrix).

![La barre de navigation une fois connecté, avec le badge du nom d'utilisateur](screenshots/authentication-user-badge.png)

Après la connexion, la barre de navigation affiche votre nom. Les super-administrateurs peuvent ouvrir **Configuration** pour accéder à **Réinitialiser**. Sur petit écran, **Menu** regroupe le nom et les actions disponibles pour ce compte.

## Jetons d'API

Une tâche de CI ou une suite de tests ne se connecte pas : elle appelle Mimicway avec un **jeton d'API**. Un super-admin le crée dans **Configuration**, puis **Jetons d'API** :

![La création d'un jeton, et son secret, affiché une seule fois](screenshots/api-tokens.png)

- **Ce qu'il peut faire** : lire, lire et modifier, ou tout. Les deux premiers agissent dans les groupes que vous choisissez, et nulle part ailleurs. Pour un test qui [vérifie seulement ce que l'application a appelé](verify-calls.md), lire suffit.
- **Jusqu'à quand** : 366 jours au plus. Un jeton expiré est refusé, et la réponse le dit.

Mimicway n'affiche le jeton qu'une fois : copiez-le dans les secrets de votre CI. Le script l'envoie avec chaque appel :

```sh
curl -H "Authorization: Bearer $MIMICWAY_TOKEN" https://mimicway.example.com/api/services
```

Un jeton divulgué ou devenu inutile se **révoque** sur le même écran, dès l'appel suivant. Le [tableau de la page de l'auditeur](security-review.md#qui-peut-appeler-quoi) dit ce que chaque sorte peut appeler. Quatre choses à savoir :

- Un jeton autre que « tout » ne modifie jamais un groupe lui-même : son nom, ses membres, son existence. Aucun jeton ne crée ni ne révoque de jeton.
- Quand un groupe est renommé, ses jetons suivent. Quand il est supprimé, ils le perdent, et un nouveau groupe du même nom ne le leur rend pas. Une réinitialisation complète supprime les groupes : les jetons qui lisent ou modifient n'ouvrent alors plus rien.
- Un jeton ne prend pas fin quand la personne qui l'a créé s'en va : l'écran dit qui a créé chacun.
- Les exports et les sauvegardes ne contiennent jamais les jetons. Ils sont dans `api-tokens.json`, dans le répertoire de données : copiez aussi ce fichier quand vous déplacez Mimicway sur une autre machine.

## Prérequis et limites

- **Désactivée par défaut.** L'activer est une décision de qui exploite Mimicway (variables d'environnement au démarrage, voir le README), pas une option de l'interface. Si vous ne savez pas si elle est active sur votre instance, regardez si un écran de connexion apparaît à l'ouverture.
- Elle nécessite un serveur Keycloak que Mimicway peut joindre. Quand l'authentification est activée mais que ses réglages manquent, Mimicway refuse de démarrer plutôt que de tourner à moitié protégé.
- **Mimicway n'a besoin d'aucune passerelle d'authentification devant lui.** Il sert son propre écran de connexion, y compris quand l'authentification est activée : la page elle-même (HTML, script, styles) est accessible sans jeton, et seule l'API de gestion (services, groupes, sauvegardes…) en exige un. Fonctionner derrière un proxy inverse ou une passerelle est possible, jamais obligatoire.
- Les services simulés eux-mêmes n'exigent jamais de jeton Mimicway : ils transportent les identifiants des applications testées.
- Les jetons sont vérifiés par Mimicway lui-même avec les clés publiées par le realm (signature, émetteur, expiration, client) ; voir le [modèle de sécurité](security.md#authentification).
- L'interface garde la session dans la mémoire de la page, jamais dans le stockage du navigateur : recharger la page ou l'ouvrir dans un autre onglet redemande la connexion, et une session prend fin quand le jeton d'accès de Keycloak expire (5 minutes par défaut, réglable dans le realm). Un script qu'une page simulée ou un backend glisserait ne trouve aucun jeton à voler.
- Seul Keycloak est pris en charge aujourd'hui, via sa connexion par mot de passe. Les autres fournisseurs OpenID Connect et une connexion par redirection du navigateur (code d'autorisation avec PKCE) sont prévus dans la [feuille de route](../../ROADMAP.md).
- Le bouton « Réinitialiser » (réinitialisation complète, voir [Administration](administration.md)) peut être affiché ou masqué indépendamment de l'authentification, mais sa présence à l'écran n'est **jamais** la protection : le serveur vérifie toujours l'autorisation.
