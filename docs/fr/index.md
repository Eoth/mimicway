[English](../en/index.md)

# Guide d'utilisation de Mimicway

Mimicway simule (« mock ») ou relaie (« proxy ») des appels HTTP vers un vrai service : tester une application sans dépendre d'un vrai backend, ou rejouer à la demande des scénarios précis (erreurs, lenteurs, données particulières). Tout se pilote depuis une interface web, sans redémarrage.

Cette page est une **vue d'ensemble rapide** : une ligne ou deux par fonctionnalité, avec un lien vers la page qui explique comment s'en servir. Si vous découvrez Mimicway, parcourez cette liste une fois pour savoir ce qui existe, puis revenez aux pages détaillées au besoin.

> Ces pages s'adressent aux personnes qui utilisent Mimicway et testent avec lui (QA, développeurs, analystes métier). L'installation et la configuration sont décrites dans le [README](../../README.fr.md), l'architecture dans [ARCHITECTURE.md](../../ARCHITECTURE.md) (en anglais) ; le modèle de sécurité dans [security.md](security.md).

![L'écran d'accueil de Mimicway avec la liste des services](screenshots/home-service-list.png)

## Commencer par le tutoriel

Vous découvrez Mimicway ? **Commencer le tutoriel**, sur un écran d'accueil vide, ou **Tutoriel** dans la barre du haut ouvre un panneau qui parcourt un premier mock en cinq étapes : créer un service, l'appeler, ajouter une règle avec une condition, voir la réponse changer, lire le journal des requêtes. Le panneau fait chaque étape et montre, par un contour, où le résultat se trouve dans la page ; tout se fait au clavier.

![Le tutoriel à sa troisième étape, au-dessus du service dont il vient d'ajouter la règle](screenshots/tutorial.png)

Il travaille sur un service de démonstration qu'il crée, jamais sur l'un des vôtres, et propose de le supprimer quand vous fermez le panneau. Fermé avant la fin, il se rouvre où il s'est arrêté. **Ne plus jamais proposer le tutoriel** le retire de l'écran d'accueil et de la barre du haut de ce navigateur ; effacer les données du site dans le navigateur le fait revenir.

## Services et routage

| Fonctionnalité | En bref |
|---|---|
| [Services et routage](services.md) | Chaque service simulé a sa propre URL (`/mon-service/...`), avec l'adresse du vrai backend, l'état du mock (actif ou non) et le type d'API (REST ou SOAP). |
| [Partir de la description d'une API](api-description.md) | Un document OpenAPI ou Swagger, ou un WSDL, devient un service avec ses règles, dont les réponses suivent les schémas du document. |
| [Groupes de services](groups.md) | Rassembler des services liés (tous ceux d'une équipe, par exemple) sous un même préfixe d'URL, avec des droits par groupe. |
| [Test de disponibilité](availability-check.md) | Un bouton qui vérifie si le vrai backend est joignable sur le réseau, sans jamais lui envoyer de vraie requête. |

## Règles et réponses simulées

| Fonctionnalité | En bref |
|---|---|
| [Règles de correspondance](matching-rules.md) | Un service peut avoir plusieurs règles : chacune fixe une méthode HTTP, un sous-chemin et des conditions (sur les paramètres, les en-têtes, le corps…) qui décident de la réponse à renvoyer. |
| [Des réponses qui changent d'un appel à l'autre](service-state.md) | Un service passe d'un état à un autre à mesure qu'il répond : une tâche en cours pendant deux appels, puis terminée. |
| [Un service qui garde ce qu'on y crée](collections.md) | Créer, lire, modifier et supprimer des éléments, gardés en mémoire, sans écrire de règle. |
| [Répondre à partir d'une table de données de test](data-tables.md) | Coller un tableur : une seule règle répond avec la ligne que la requête demande. |
| [Une autre réponse pour le test qui la demande](scenarios.md) | Une règle contient plusieurs réponses nommées, et chaque requête dit laquelle elle veut. |
| [Rappeler après la réponse : les webhooks](callbacks.md) | Une règle répond « accepté », puis Mimicway appelle l'adresse donnée par la requête, avec ses valeurs. |
| [Tester une application qui appelle un modèle de langage](language-model.md) | Un pack à importer répond à la place du modèle : en flux, le même texte pour la même question, ses pannes à la demande. |
| [Basculer plusieurs services d'un coup : les situations](situations.md) | « La banque est en panne » : un clic donne à plusieurs règles, dans plusieurs services, le scénario prévu pour cela. |
| [Figer ou décaler l'heure des réponses](frozen-time.md) | Une requête, ou un service, dit quelle heure il est : les dates ne font plus échouer un test le lendemain. |
| [Réponses et templates](responses-and-templates.md) | Construire la réponse (JSON ou XML) dans un éditeur visuel, avec des données factices (noms, adresses…) et des pannes et lenteurs simulées (mode Chaos). |
| [Scripts Rhai](rhai-scripts.md) | Pour les cas avancés : un court script calcule des valeurs (dates, nombres aléatoires ou stables, UUID…) que la réponse reprend. |
| [Testeur de règle et détection de conflits](rule-tester-and-conflicts.md) | Vérifier qu'une règle fonctionne contre une vraie requête déjà reçue, et être averti quand une nouvelle règle risque d'entrer en conflit avec une règle existante. |

## Suivi et diagnostic

| Fonctionnalité | En bref |
|---|---|
| [Journal des requêtes](request-log.md) | Les dernières requêtes reçues par Mimicway, dans l'interface : comprendre pourquoi une règle a matché, ou pas. |
| [Vérifier ce que l'application a appelé](verify-calls.md) | Un test affirme que l'application a fait un appel, combien de fois et avec quoi, en Java ou en JavaScript. |
| [Enregistrer et rejouer](record-and-replay.md) | Pour un service en mode proxy : enregistrer une session avec le vrai service, puis donner les mêmes réponses aux mêmes requêtes sans lui. |
| [Observation de trafic et suggestions de règles](traffic-observation.md) | Pour un service en mode proxy pur : observer le trafic réel (à la demande) et se voir proposer des règles de mock à partir des appels réellement vus. |

## Sauvegardes et administration

| Fonctionnalité | En bref |
|---|---|
| [Sauvegardes et restauration](backups-and-restore.md) | La configuration est sauvegardée avant chaque changement ; un état antérieur se restaure en un clic. |
| [Qui a modifié quoi](audit-log.md) | Chaque modification des mocks, avec son auteur, son heure et les lignes qui changent ; s'exporte en lignes JSON. |
| [Des mocks écrits dans des fichiers](mocks-as-files.md) | Des mocks relus et versionnés avec l'application : Mimicway les lit dans un dossier, suit ses changements, et une commande les vérifie en CI. |
| [Administration (import, export, réinitialisation, mode sombre, langue)](administration.md) | Exporter ou importer toute la configuration sous forme de fichier, tout réinitialiser, changer de thème et de langue. |

## Sécurité et intégrations

| Fonctionnalité | En bref |
|---|---|
| [Authentification](authentication.md) | Optionnelle : Mimicway peut exiger une connexion, par votre fournisseur d'identité, avec des droits différents selon l'utilisateur et le groupe. |
| [Messagerie Kafka](kafka-messaging.md) | Optionnelle : au-delà du HTTP, Mimicway peut aussi répondre à des messages Kafka (nécessite une version compilée avec ce support). |
| [Mocks TCP bruts](raw-tcp.md) | Optionnels : remplacer un serveur qui parle un protocole binaire simple, une réponse fixe par message (nécessite une version compilée avec ce support). |
| [L'API en six étapes](api-tour.md) | Tout ce que fait l'interface, scripté avec `curl` : un service simulé, une condition, une règle relayée, le journal des requêtes. |
| [Le dossier du relecteur sécurité](security-review.md) | Les questions que pose une équipe sécurité avant d'approuver un outil, chacune avec sa réponse et sa preuve. |
| [Modèle de sécurité](security.md) | Ce que Mimicway expose, à quoi il se connecte, à qui il fait confiance, et comment durcir un déploiement. |
