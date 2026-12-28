[English](../en/administration.md)

# Administration : import, export, réinitialisation, mode sombre

Ouvrez **Configuration** en haut de la page pour exporter, importer, restaurer une sauvegarde ou réinitialiser l’instance selon vos droits. Sur petit écran, ouvrez **Menu**. Vous y trouverez aussi la langue et le thème. La touche **Échap** referme le menu.

## Export : enregistrer toute la configuration dans un fichier

**« Export »** télécharge un fichier qui contient toute la configuration actuelle (tous les services, groupes et règles) : pratique pour partager une configuration avec un collègue, la versionner, ou en garder une copie avant un changement risqué.

![Le bouton Export dans le menu Configuration](screenshots/administration-export-button.png)

### Exporter un seul service ou un seul groupe

La page d'un service et chaque groupe de l'écran « Groupes » ont leur propre bouton **« Export »** : le fichier contient ce service, ou tous les services de ce groupe, avec leurs règles. C'est ce qu'il faut à une autre équipe pour appeler les mêmes mocks sur son instance. Il laisse de côté les membres du groupe et ce que l'observation automatique note pour elle-même. Il contient les règles telles qu'elles sont, avec les identifiants que vous y avez peut-être écrits : relisez-le avant de le partager.

## Import : charger une configuration depuis un fichier

**« Import »** charge un fichier exporté auparavant, entier ou partiel, ou un [pack prêt à l'emploi](#packs-prêts-à-lemploi). Avant tout changement, le serveur compare le fichier à ce qui est ici, et la fenêtre le dit pour chaque groupe et chaque service :

- **Nouveau** : il sera ajouté. Un nouveau groupe dont le code est déjà pris ici en reçoit un autre, et la fenêtre dit sous quelle adresse ses services répondront.
- **Déjà ici** : le même, rien à faire. Un groupe du même nom reste tel quel, avec son code, ses membres et ses [tables de données](data-tables.md).
- **Différent ici** : un service de ce nom existe avec d'autres réglages ou d'autres règles ; la fenêtre les nomme. Il reste tel quel, sauf si vous cochez **« Remplacer celui d'ici »**.
- **Impossible à importer** : avec la raison, un droit que vous n'avez pas par exemple.

![L'import d'un fichier face à des services modifiés : l'un diffère, avec les règles qui ont changé et une case pour le remplacer, l'autre est déjà ici](screenshots/administration-import-differences.png)

Choisissez ensuite :

- **Ajouter ce qui manque** (**Ajouter et remplacer** dès qu'une case est cochée) ajoute les groupes et services nouveaux et remplace ceux que vous avez choisis. Le reste n'est pas touché.
- **Remplacer tout** : le fichier remplace toute la configuration. Il doit suivre les règles qu'imposerait la création de ses groupes et services un par un : si deux de ses services portent le même nom dans un groupe, par exemple, l'import est refusé avec ce conflit et rien ne change. Avec l'authentification, seuls les super-admins ont ce bouton.
- **Annuler** laisse la configuration intacte.

![La fenêtre d'import pour un fichier qui contient 1 service et 1 groupe, tous deux nouveaux : Annuler, Remplacer tout ou Ajouter ce qui manque](screenshots/administration-import-dialog.png)

> Une [sauvegarde automatique](backups-and-restore.md) de l'état précédent est écrite avant l'import (un ajout la partage avec les changements de la même minute) : une erreur reste réversible.

## Packs prêts à l'emploi

Le dossier `examples/` du dépôt contient des fichiers à importer tels quels, puis à modifier :

| Pack | Ce à quoi il répond |
|---|---|
| [oauth2-provider.json](../../examples/oauth2-provider.json) | Un fournisseur OAuth 2.0 et OpenID Connect : découverte, autorisation avec un code, jetons, informations sur l'utilisateur, introspection, révocation. Le secret de client `wrong`, le code `expired` et le jeton `expired` donnent les erreurs. Les jetons sont opaques : pas d'`id_token` signé. |
| [payment-flow.json](../../examples/payment-flow.json) | Une API de paiement : créer, lire, lister, capturer, rembourser. La carte `4000000000000002` est refusée, un montant absent est une erreur, et le paiement `unknown` n'existe pas. |
| [language-model.json](../../examples/language-model.json) | Un modèle de langage derrière l'API de conversation habituelle : des réponses en flux, les mêmes pour la même question, et les pannes avec lesquelles une application doit vivre. Voir [sa page](language-model.md). |
| [devops-toolchain.json](../../examples/devops-toolchain.json) | Les outils d'une chaîne de CI : GitLab, Jenkins, Wiki.js et Keycloak, dans un groupe, avec de temps en temps des erreurs et des délais. |

Chaque paiement et chaque jeton est inventé sur le moment : un pack ne garde rien d'un appel à l'autre.

## Réinitialisation complète

**« Réinitialiser »** supprime **tous** les services et groupes d'un coup. C'est destructeur, d'où une double protection :

- Une **confirmation explicite** est exigée : le bouton de confirmation ne se déverrouille qu'une fois un mot-clé exact saisi, si bien qu'on ne peut pas le cliquer par accident.
- Une [sauvegarde spéciale](backups-and-restore.md), hors de portée de la rotation normale pendant 30 jours, est écrite juste avant, pour permettre un retour en arrière.

Le mot-clé est `EFFACER` : le bouton de confirmation reste grisé tant qu'il n'est pas saisi exactement, en majuscules.

![La confirmation de réinitialisation avec le mot-clé EFFACER saisi : le bouton « Réinitialiser » est déverrouillé](screenshots/administration-reset-confirmation.png)

## Mode sombre

Le bouton **« Sombre »/« Clair »** de la barre de navigation change le thème visuel. Votre choix est retenu pour vos prochaines visites ; tant que vous n'avez pas choisi, le thème suit la préférence de votre navigateur ou de votre système.

## Langue

Le sélecteur de langue de la barre de navigation fait passer l'interface d'une langue disponible à l'autre (l'anglais et le français aujourd'hui). Votre choix est retenu ; tant que vous n'avez pas choisi, l'interface suit la langue de votre navigateur, et à défaut l'anglais. Les messages d'erreur du serveur suivent le même choix.

## Prérequis et limites

- Aucun prérequis : disponible dans toutes les installations.
- « Réinitialiser » n'est affiché qu'aux utilisateurs autorisés à s'en servir (les super-admins quand l'[authentification](authentication.md) est activée ; sinon, son affichage dépend d'un réglage choisi par qui exploite votre instance). Dans tous les cas, le serveur vérifie lui-même l'autorisation : masquer ou afficher le bouton n'est jamais la protection.
- L'import d'une partie passe par une requête par groupe et par service : si l'une échoue, celles d'avant restent, et importer le fichier une nouvelle fois ajoute ce qui manque.
- Remplacer un service le remplace en entier, règles comprises : l'import ne mélange pas les règles de deux versions.
