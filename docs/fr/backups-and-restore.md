[English](../en/backups-and-restore.md)

# Sauvegardes et restauration

Mimicway protège votre configuration contre les erreurs de manipulation : avant les changements, l'état précédent est sauvegardé, si bien que vous pouvez toujours revenir en arrière.

## Sauvegardes automatiques

Avant un changement de la configuration (création, modification ou suppression d'un service ou d'une règle, restauration d'une sauvegarde…), l'état précédent est copié dans un historique de sauvegardes, **sans aucune action de votre part**.

Seules les sauvegardes les plus récentes sont conservées (`BACKUP_MAX_COUNT`, 5 par défaut) : les plus anciennes sont retirées à mesure que de nouvelles arrivent. Pour qu'elles couvrent plus que les derniers clics :

- **Les changements faits en rafale partagent une sauvegarde**, prise avant le premier d'entre eux. Un changement n'est sauvegardé que si la dernière sauvegarde a une minute (`BACKUP_MIN_INTERVAL_SECS`, 60 par défaut ; `0` sauvegarde chaque changement). Fusionner un import, qui envoie une requête par groupe et par service, fait au plus une sauvegarde. Revenir à une sauvegarde annule donc tous les changements faits dans la minute qui l'a suivie.
- **Restaurer une sauvegarde et importer un fichier qui remplace tout sauvegardent toujours d'abord**, à tout moment ; une réinitialisation complète fait plutôt la sauvegarde spéciale ci-dessous.
- **Enregistrer sans rien changer n'écrit rien**, et une sauvegarde identique à la plus récente n'est pas faite deux fois.

## Restaurer une sauvegarde

Ouvrez **Configuration** (ou **Menu** sur petit écran), puis **Sauvegardes**. Chaque sauvegarde indique sa date et sa taille et propose un bouton de restauration.

![La liste des sauvegardes avec un bouton de restauration](screenshots/backups-list.png)

Une restauration sauvegarde d'abord l'état qu'elle écrase : même une restauration peut être annulée.

![Confirmation avant la restauration d'une sauvegarde](screenshots/backups-restore-confirmation.png)

## Une sauvegarde spéciale avant une réinitialisation complète

Avant une [réinitialisation complète](administration.md) (qui supprime tous les services), sa sauvegarde est écrite dans un emplacement protégé, hors de portée de la rotation normale pendant 30 jours : le temps de s'apercevoir de l'erreur et de la restaurer si la réinitialisation n'était pas voulue. Elle contient le dernier changement fait avant la réinitialisation, et aucune sauvegarde ordinaire ne la répète. Les 10 plus récentes sont conservées (`PROTECTED_BACKUP_MAX_COUNT`) : une suite de tests qui réinitialise avant chaque test ne remplit pas le disque.

## Prérequis et limites

- Aucun prérequis : disponible dans toutes les installations, toujours actif.
- Lister et restaurer les sauvegardes est réservé aux **super-admins** quand l'[authentification](authentication.md) est activée. Sans authentification, tout le monde peut s'en servir (comme du reste de l'interface dans ce mode).
- Sauvegardes et restaurations portent sur **toute la configuration** (tous les services et groupes) : un service seul ne peut pas être restauré isolément depuis une ancienne sauvegarde.
- Une sauvegarde nomme les [fichiers](responses-and-templates.md#une-réponse-qui-est-un-fichier--pdf-image-archive) avec lesquels ses règles répondent, sans les copier : un fichier qu'une sauvegarde nomme n'est jamais retiré de `files/`.
- `backups/` et `backups/protected/` sont de vrais répertoires sous le répertoire de données : Mimicway les résout avant chaque copie ou suppression et refuse un lien symbolique qui mène hors du répertoire de données, pour ne rien écrire ni supprimer ailleurs. Pour garder les sauvegardes sur un autre disque, montez-le à cet endroit.
