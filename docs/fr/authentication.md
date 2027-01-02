[English](../en/authentication.md)

# Authentification

Par défaut, Mimicway est **ouvert à toute personne** qui peut l'atteindre : n'importe qui peut tout voir et tout modifier, sans se connecter. Cela convient au poste d'un développeur ou à un environnement de test fermé, et c'est pourquoi le binaire n'écoute par défaut que sur la machine locale. L'authentification peut être **activée** au besoin, par exemple pour un environnement partagé entre plusieurs équipes.

## Fonctionnement une fois activée

Avec l'authentification activée, Mimicway s'appuie sur le **fournisseur d'identité** que votre organisation exploite déjà (Keycloak, Entra ID, Okta, Auth0, Google, GitLab, ou tout autre qui parle OpenID Connect). Un écran de connexion apparaît ; son bouton mène à la page du fournisseur, où chacun se connecte comme pour ses autres outils, second facteur compris, et revient connecté. Mimicway ne voit jamais de mot de passe.

![L'écran de connexion, dont le bouton mène à la page du fournisseur](screenshots/authentication-provider-screen.png)

Un Keycloak réglé pour une version précédente de Mimicway garde sa propre entrée, [un mot de passe saisi dans Mimicway](#se-connecter-avec-un-mot-de-passe-keycloak).

Les droits d'accès dépendent alors :

- De l'appartenance de l'utilisateur aux [groupes de services](groups.md) : les administrateurs d'un groupe gèrent le groupe et ses services, les membres travaillent sur ses services.
- D'une liste de **super-admins**, qui peuvent tout faire, y compris les actions sensibles (réinitialisation complète, restauration de sauvegardes, services hors groupe, mocks TCP bruts, journal et simulateur des messages Kafka).

Les droits exacts de chaque point d'accès sont listés dans le [guide du relecteur](../../REVIEWING.md#authorization-matrix).

![La barre de navigation une fois connecté, avec le badge du nom d'utilisateur](screenshots/authentication-user-badge.png)

Après la connexion, la barre de navigation affiche votre nom. Les super-administrateurs peuvent ouvrir **Configuration** pour accéder à **Réinitialiser**. Sur petit écran, **Menu** regroupe le nom et les actions disponibles pour ce compte.

## Brancher votre fournisseur

La personne qui exploite Mimicway le fait une fois, par des variables d'environnement lues au démarrage :

1. Chez le fournisseur, déclarez une **application web** qui utilise le flux *authorization code*, avec une seule adresse de redirection : celle de Mimicway, par exemple `https://mimicway.example.com/`. Elle doit être en `https`, sauf sur votre propre machine (`http://localhost:7342/`).
2. Donnez à Mimicway ce que le fournisseur affiche :

   ```sh
   AUTH_ENABLED=true
   OIDC_ISSUER=https://keycloak.example.com/realms/my-realm
   OIDC_CLIENT_ID=mimicway
   OIDC_CLIENT_SECRET=…            # quand le fournisseur en donne un
   OIDC_REDIRECT_URI=https://mimicway.example.com/
   OIDC_SIGN_IN_GROUPS=testers     # qui peut se connecter : tout le monde, s'il n'est pas fixé
   OIDC_ADMIN_GROUPS=platform      # qui a tous les droits, en plus de SUPER_ADMINS
   ```

3. Démarrez-le, et lisez son journal : il dit que le fournisseur est trouvé, ou ce qui ne va pas.

| Fournisseur | `OIDC_ISSUER` | À savoir |
|---|---|---|
| Keycloak | `https://keycloak.example.com/realms/my-realm` | Pour les groupes, ajoutez au client un mapper *Group Membership* nommé `groups`, sans le chemin complet. Pour les rôles du realm, fixez `OIDC_GROUPS_CLAIM=/realm_access/roles` et activez *Add to ID token* dans le mapper *realm roles* de la portée `roles`. |
| Entra ID | `https://login.microsoftonline.com/<identifiant du tenant>/v2.0` | Demande un secret de client. Les adresses `common` et `organizations`, où se connectent les comptes de n'importe quelle entreprise, sont refusées. Les groupes arrivent sous forme d'identifiants, pas de noms ; les rôles d'application sont plus lisibles : `OIDC_GROUPS_CLAIM=roles`. |
| Okta | `https://<entreprise>.okta.com` | Pour les groupes, ajoutez un *Groups claim filter* à l'application, et `OIDC_SCOPES=openid profile groups`. |
| Auth0 | `https://<tenant>.auth0.com/` | La barre oblique finale fait partie du nom. Groupes et rôles arrivent dans un champ qu'une Action ajoute, sous le nom que vous lui donnez. |
| Google | `https://accounts.google.com` | Demande un secret de client, et `OIDC_USERNAME_CLAIM=email`. Pour ne laisser entrer que votre entreprise : `OIDC_GROUPS_CLAIM=hd` et `OIDC_SIGN_IN_GROUPS=example.com`. |
| GitLab | `https://gitlab.com`, ou le vôtre | Demande un secret de client. Les groupes sont les chemins de ceux auxquels la personne appartient. |

Keycloak est essayé à la main à chaque modification de cette partie, et les règles d'OpenID Connect par [la suite de conformité de l'OpenID Foundation](https://openid.net/certification/testing/). Les autres lignes viennent de ce que publie chaque fournisseur : personne ne les a encore essayées avec un vrai compte, alors [dites-nous](https://github.com/Eoth/mimicway/issues) ce qui diffère.

**Qui est qui.** Vos groupes et `SUPER_ADMINS` contiennent des noms : par défaut, le `preferred_username` du fournisseur. Le premier compte qui se connecte sous un nom le garde. Si le fournisseur donne plus tard ce nom à une autre personne, Mimicway refuse la nouvelle venue tant qu'un groupe contient le nom (sauf si le fournisseur en fait un super-administrateur) : retirez-le des groupes, laissez la nouvelle venue se connecter, puis remettez-le. Choisissez un nom que votre fournisseur ne donne qu'à une personne à la fois et que chacun ne peut pas changer lui-même : un nom que tout le monde peut prendre va au premier venu. Ces comptes sont dans `accounts.json`, dans le répertoire de données ; les exports et les sauvegardes ne les contiennent pas : copiez aussi ce fichier quand vous déplacez Mimicway sur une autre machine. Après la restauration d'une vieille sauvegarde, relisez ses groupes : un nom qui s'y trouve a pu changer de main depuis.

**Quand vous changez de fournisseur**, un nom peut y être celui de quelqu'un d'autre. Mimicway refuse de démarrer tant que `OIDC_FORMER_ISSUER` ne contient pas l'ancienne adresse : relisez d'abord vos groupes. Avec Entra ID, une autre application (`OIDC_CLIENT_ID`) change aussi l'identité de chacun, et personne ne retrouve son nom : relisez vos groupes, arrêtez Mimicway, supprimez `accounts.json` et redémarrez-le.

### Se connecter avec un mot de passe Keycloak

Avec les variables `KEYCLOAK_*` à la place des `OIDC_*`, Mimicway affiche un formulaire à lui et Keycloak juge le mot de passe. Il continue de fonctionner, mais un second facteur ne peut pas y passer, et la norme actuelle (OAuth 2.1) l'abandonne : préférez la page de Keycloak.

![Le formulaire qui prend un mot de passe Keycloak](screenshots/authentication-login-screen.png)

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
- Elle nécessite un fournisseur d'identité que Mimicway et les navigateurs peuvent joindre. Quand l'authentification est activée mais que ses réglages manquent, Mimicway refuse de démarrer plutôt que de tourner à moitié protégé.
- **Mimicway n'a besoin d'aucune passerelle d'authentification devant lui.** Il sert son propre écran de connexion, y compris quand l'authentification est activée : la page elle-même (HTML, script, styles) est accessible sans jeton, et seule l'API de gestion (services, groupes, sauvegardes…) en exige un. Fonctionner derrière un proxy inverse ou une passerelle est possible, jamais obligatoire.
- Les services simulés eux-mêmes n'exigent jamais de jeton Mimicway : ils transportent les identifiants des applications testées.
- Ce que dit le fournisseur est vérifié par Mimicway lui-même, avec les clés que le fournisseur publie ; voir le [modèle de sécurité](security.md#authentification).
- L'interface garde la session dans la mémoire de la page, jamais dans le stockage du navigateur : recharger la page ou l'ouvrir dans un autre onglet redemande la connexion, ce qui prend un clic tant que le fournisseur se souvient de vous. Un script qu'une page simulée ou un backend glisserait ne trouve aucun jeton à voler.
- Une session dure 8 heures au plus, et prend fin quand vous vous déconnectez ou quand Mimicway redémarre. Les droits que donnent les groupes du fournisseur sont lus à la connexion : une personne qu'on y retire d'un groupe les garde jusqu'à la fin de sa session. Ceux des groupes de Mimicway changent aussitôt. Avec un mot de passe Keycloak, une session prend fin avec le jeton d'accès de Keycloak (5 minutes par défaut, réglable dans le realm).
- Se déconnecter termine la session de Mimicway, pas celle du fournisseur : sur un poste partagé, déconnectez-vous aussi là-bas.
- Le bouton « Réinitialiser » (réinitialisation complète, voir [Administration](administration.md)) peut être affiché ou masqué indépendamment de l'authentification, mais sa présence à l'écran n'est **jamais** la protection : le serveur vérifie toujours l'autorisation.
