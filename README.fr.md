[English](README.md)

# Mimicway

[![CI](https://github.com/Eoth/mimicway/actions/workflows/ci.yml/badge.svg)](https://github.com/Eoth/mimicway/actions/workflows/ci.yml) [![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/Eoth/mimicway/badge)](https://scorecard.dev/viewer/?uri=github.com/Eoth/mimicway) [![XERJ Corpus Hub contributor](https://hub.xerj.org/contributors/Eoth/badge.svg)](https://hub.xerj.org/contributors/Eoth)

Simulez ou relayez n'importe quelle API HTTP, une règle à la fois, depuis une interface web. Un seul binaire autonome : ni base de données, ni agent, ni compte cloud. [Essayez-le dans votre navigateur](https://eoth.github.io/mimicway/fr/).

![Comment fonctionne Mimicway : votre application appelle Mimicway au lieu de la vraie API ; une règle répond par un mock, une autre relaie vers la vraie API, et le journal des requêtes garde chaque appel](docs/fr/screenshots/how-it-works.svg)

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/fr/screenshots/home-service-list.png">
  <img src="docs/fr/screenshots/demo-tour.webp" width="960" alt="Un premier mock en sept écrans : la liste des services, simulés ou réels ; l'URL qu'appelle votre application au lieu de la vraie API ; une condition sur la query ; la règle essayée sur un appel réel de l'application ; une réponse d'exemple dont le nom et la ville deviennent de fausses données ; une règle passée en relais vers la vraie API ; le journal des requêtes avec la règle qui a répondu à chaque appel.">
</picture>

Mimicway se place entre l'application que vous testez et les services qu'elle appelle. Chaque service déclaré reçoit son propre espace d'URL sur Mimicway ; chaque requête qui l'atteint reçoit soit la réponse d'une règle que vous avez écrite (réponse fixe, templatée ou scriptée, avec latence et erreurs en option), soit est transmise au vrai backend. Tout se modifie à chaud depuis l'interface ou l'API REST, sans rien redémarrer.

- **Mock et proxy côte à côte** : un service entier, ou une seule règle, peut basculer entre une réponse simulée et le vrai backend. Simulez seulement les appels dont vous avez besoin ; laissez passer le reste.
- **Des règles qui lisent la requête** : conditions sur les paramètres de chemin, la query, les en-têtes, le corps JSON, le corps XML (XPath, SOAP) et les champs de formulaire, combinées en ET/OU.
- **Des réponses qui ont l'air vraies** : templates avec valeurs de la requête et données factices, constructeur visuel JSON/XML, scripts Rhai optionnels pour des valeurs calculées ou déterministes, mode Chaos pour la latence et les erreurs.
- **Du trafic réel aux mocks** : enregistrez une session avec le vrai service et rejouez-la sans lui, ou observez ce qu'un service relayé renvoie vraiment et acceptez les règles suggérées au lieu de les écrire à la main, puis suivez les services que ses réponses désignent.
- **Conçu pour être audité** : aucune télémétrie, quatre flux sortants documentés, local uniquement par défaut, aucun code `unsafe` hormis l'allocateur de 100 lignes qui borne la mémoire des scripts, dépendances vérifiées en CI. Voir [La confiance en bref](#la-confiance-en-bref).

> Mimicway s'appelait lightMock jusqu'à la version 0.1. La mise à jour conserve vos données, vos URL et vos réglages ; [MIGRATING.md](MIGRATING.md) (en anglais) liste les quelques noms à mettre à jour.

L'interface est disponible en anglais et en français ; ajouter une langue tient en un fichier (voir [Traductions](#traductions)).

## La confiance en bref

Mimicway est pensé pour les réseaux d'entreprise où chaque flux sortant doit être justifié. En résumé :

| Question | Réponse |
|---|---|
| Contacte-t-il un serveur de l'éditeur ? | Non. Il n'y a ni télémétrie, ni vérification de mise à jour, ni serveur d'éditeur. |
| À quoi se connecte-t-il ? | Seulement à ce que vous configurez : le backend d'un service relayé, le test TCP de ce backend quand vous cliquez sur « Tester », votre fournisseur d'identité si l'authentification est activée, vos brokers Kafka si cette fonctionnalité est compilée et activée. Tant que l'observation automatique est active pour un service, aussi les adresses que ses réponses nomment. |
| Puis-je le vérifier sur mon instance ? | Oui. `mimicway report` énumère ses flux sortants, le dossier où elle écrit et ses limites, sans la démarrer. La CI fait tourner chaque instance de ses tests de bout en bout sous une trace de ses appels système, et échoue si l'une d'elles modifie un fichier hors de son dossier de données, joint un hôte qu'on ne lui a pas donné ou lance un programme. |
| Qui peut l'atteindre ? | Par défaut, il n'écoute que sur `127.0.0.1`. Les conteneurs choisissent d'écouter sur toutes les interfaces avec `BIND_ADDRESS=0.0.0.0`. |
| Une page web peut-elle le piloter ? | Non. L'API de gestion refuse les écritures intersites, les origines CORS étrangères et, sans authentification, les requêtes adressées à un autre nom que `localhost`, une adresse IP ou les noms d'`ALLOWED_HOSTS` (DNS rebinding). |
| Garde-t-il des secrets issus du trafic ? | Non. `Authorization`, les cookies et les en-têtes de clé d'API sont remplacés par `[redacted]` dans les journaux, l'observation et les suggestions ; les URL perdent leurs identifiants. |
| Un script peut-il s'échapper ? | Les scripts Rhai n'ont accès ni aux fichiers, ni au réseau, ni à `eval`, et sont bornés en opérations, en durée, en mémoire, en variables, en taille de chaque valeur et en profondeur. |
| Du code non sûr ? | `#![forbid(unsafe_code)]` dans l'application, tests compris. Une exception : l'allocateur global qui compte la mémoire des exécutions de script ([`alloc/`](alloc/README.md), vérifié sous Miri). |
| Chaîne d'approvisionnement ? | `Cargo.lock` et `package-lock.json` versionnés, actions de CI et images de base épinglées par empreinte ; `cargo-deny` (vulnérabilités, licences, sources), `npm audit`, Trivy et gitleaks tournent en CI. Les versions publiées livrent des SBOM, des attestations de provenance, une image signée et un chart Helm signé. |

Pour l'approuver : [le dossier du relecteur sécurité](docs/fr/security-review.md), les questions habituelles sur une page, chacune avec sa réponse et sa preuve. Le détail, avec le code qui appuie chaque affirmation : [modèle de sécurité](docs/fr/security.md). Un parcours guidé du code pour un relecteur, avec des commandes pour vérifier les affirmations vous-même : [REVIEWING.md](REVIEWING.md) (en anglais). Signaler une vulnérabilité : [SECURITY.md](SECURITY.md) (en anglais).

## Démarrage rapide

### Avec Docker

```bash
docker run --rm -p 127.0.0.1:7342:7342 -v mimicway-data:/data ghcr.io/eoth/mimicway
```

Le port n'est publié que sur cette machine : sans [authentification](docs/fr/authentication.md), quiconque l'atteint peut modifier tous les mocks et faire appeler par Mimicway n'importe quel hôte que son réseau atteint. Ne le publiez sur toutes les interfaces (`-p 7342:7342`) que sur un réseau de confiance, ou avec l'authentification activée.

L'image est publiée pour amd64 et arm64 à chaque version, signée et accompagnée de sa provenance de compilation ([vérifier une version](SECURITY.md#verifying-a-release)). Pour la construire vous-même : `docker build -t mimicway .`.

### Télécharger une version

Chaque [version](https://github.com/Eoth/mimicway/releases) fournit un binaire en un seul fichier par plateforme, avec l'interface incluse :

| Plateforme | Archive |
| --- | --- |
| Linux x86_64 (statique) | `mimicway-<version>-x86_64-unknown-linux-musl.tar.gz` |
| Linux arm64 (statique) | `mimicway-<version>-aarch64-unknown-linux-musl.tar.gz` |
| macOS Intel | `mimicway-<version>-x86_64-apple-darwin.tar.gz` |
| macOS Apple Silicon | `mimicway-<version>-aarch64-apple-darwin.tar.gz` |
| Windows x86_64 | `mimicway-<version>-x86_64-pc-windows-msvc.zip` |

```bash
tar xzf mimicway-0.6.0-x86_64-unknown-linux-musl.tar.gz    # sous Windows, décompressez le .zip
cd mimicway-0.6.0-x86_64-unknown-linux-musl && ./mimicway   # mimicway.exe sous Windows
```

Chaque archive contient le binaire, la licence, ce README et le journal des changements. La version publie aussi, pour chaque archive, sa somme de contrôle (`SHA256SUMS`), sa signature (`.sigstore.json`) et sa provenance de compilation (`.intoto.jsonl`), ainsi que les deux SBOM : [vérifier une version](SECURITY.md#verifying-a-release) montre comment les contrôler avant de lancer quoi que ce soit. Les binaires macOS ne sont pas notarisés : une copie téléchargée par un navigateur est mise en quarantaine, et `xattr -d com.apple.quarantine mimicway` la laisse s'exécuter ; une copie téléchargée avec `curl` ne l'est pas.

Ouvrez le lien que Mimicway affiche au démarrage, <http://localhost:7342> par défaut. Si votre navigateur propose d'installer l'application web, vous pouvez garder l'interface dans sa propre fenêtre ; Mimicway doit rester en fonctionnement. L'interface demande Chrome ou Edge 111, Firefox 114, Safari 16.4 ou plus récent (navigateurs sortis depuis mars 2023).

### Depuis les sources

Prérequis : Rust 1.85+ (édition 2024), Node.js 22.12+ avec npm. Des scripts d'amorçage construisent le tout : celui de [Windows](scripts/bootstrap-windows.ps1) installe d'abord Rust et Node.js avec winget s'ils manquent ; celui de [Linux/macOS](scripts/bootstrap-linux.sh) vérifie leurs versions et, s'il en manque une ou qu'elle est trop ancienne, indique où l'installer, sans rien télécharger lui-même.

```bash
cd frontend && npm ci && npm run build && cd ..
cargo build --release
./target/release/mimicway          # mimicway.exe sous Windows
```

Construire l'interface d'abord l'intègre au binaire : `target/release/mimicway` se suffit alors à lui-même, et garde ses données dans `./data` par défaut (voir [Configuration](#configuration)).

### Votre premier mock

Ouvrez <http://localhost:7342>. Sur une instance vide, **Commencer le tutoriel** parcourt un premier mock en cinq étapes, sur un service de démonstration à lui : le créer, l'appeler, ajouter une règle avec une condition, voir la réponse changer, lire le journal des requêtes. Le bouton **Charger un exemple** crée un service `users-api` à essayer (`GET /users-api/users/42`) ; la démo en haut de cette page montre les mêmes écrans. Pour une vue plus complète, importez [examples/devops-toolchain.json](examples/devops-toolchain.json) (mocks de GitLab, Jenkins, Wiki.js et Keycloak) avec le bouton Import de l'interface. Pour faire la même chose depuis un script ou un job de CI, [l'API en six étapes](docs/fr/api-tour.md) le montre avec `curl`.

## Concepts

**Service.** Un point d'entrée nommé. Il est exposé sous `/{name}/{listen_path}`, ou `/{group_code}/{name}/{listen_path}` quand il appartient à un groupe. Un `listen_path` vide capte tout ce qui est sous `/{name}/`. Quand une requête est transmise, le préfixe `/{group_code}/{name}` est retiré et le reste est ajouté à `real_target_url`.

**Règle.** Un service contient une liste ordonnée de règles. Chaque règle a sa propre méthode HTTP, un `sub_path` optionnel, des conditions et une action : répondre par un mock, ou transmettre au backend. La première règle qui correspond l'emporte ; quand aucune ne correspond, Mimicway répond 404 et le journal des requêtes l'enregistre.

**Interrupteur mock / proxy.** Avec `is_mocked` désactivé, un service transmet chaque requête à `real_target_url` et ses règles attendent. Activé, les règles répondent ; `action: proxy` sur une règle ne transmet que les requêtes que cette règle matche (mock partiel). Un service sans cible est purement mocké.

| Service | listen_path | Règle | URL à appeler |
|---|---|---|---|
| `insee` | `/v4/sirene/{siret}` | `GET` | `GET /insee/v4/sirene/44306184100047` |
| `accounts` | `/login` | `POST` | `POST /accounts/login` |
| `users` | *(vide)* | `GET`, sub_path `/{id}` | `GET /users/42` |

**Groupe.** Des services peuvent être réunis dans un groupe : affichés ensemble dans l'interface, préfixés dans les URL par le code de 5 caractères du groupe et, quand l'authentification est activée, gérés par les administrateurs et les membres du groupe.

## Fonctionnalités

La barre du haut garde les boutons Logs et Groupes à portée de main. Ouvrez **Configuration** pour importer, exporter ou accéder aux sauvegardes. Sur petit écran, **Menu** regroupe ces actions, la langue et le thème.

| Domaine | Ce que vous obtenez | Guide |
|---|---|---|
| Services et routage | Espace d'URL par service, REST ou SOAP (les requêtes WSDL peuvent contourner le mock) | [Services](docs/fr/services.md) |
| Groupes | Préfixe d'URL commun, administrateurs et membres par groupe | [Groupes](docs/fr/groups.md) |
| Règles de correspondance | Méthode, sous-chemin, conditions sur le chemin, la query, les en-têtes, le JSON, le XML/XPath, le formulaire ; ET/OU | [Règles de correspondance](docs/fr/matching-rules.md) |
| Réponses qui changent d'un appel à l'autre | Un service dans un état nommé, que ses règles font changer : « en cours » pendant deux appels, puis « terminé » | [État d'un service](docs/fr/service-state.md) |
| Un service qui garde ce qu'on y crée | Créer, puis relire : des commandes ou des clients gardés en mémoire, modifiés et supprimés par les appels, sans règle | [Collections](docs/fr/collections.md) |
| Réponses tirées d'une table de données de test | Vingt clients dans un tableur, une seule règle : elle répond avec la ligne que la requête demande | [Tables de données](docs/fr/data-tables.md) |
| Scénarios choisis par la requête | Une règle, plusieurs réponses nommées : un test demande « refused » ou « timeout » par un en-tête, un paramètre ou un cookie, sans gêner les autres | [Scénarios](docs/fr/scenarios.md) |
| Rappels (webhooks) | Une règle répond « accepté », puis rappelle l'adresse donnée par la requête, après un délai, avec les valeurs de la requête | [Rappels](docs/fr/callbacks.md) |
| Un faux modèle de langage | Des réponses de conversation en flux, les mêmes pour la même question, avec limite de débit, premier mot lent et flux coupé à la demande : un pack à importer | [Modèle de langage](docs/fr/language-model.md) |
| Heure figée ou décalée | Une requête dit `X-Mimicway-Time: 2026-12-31`, ou un service a sa propre heure : les dates des réponses suivent | [Heure figée](docs/fr/frozen-time.md) |
| Situations | « La banque est en panne » : un clic bascule les règles de plusieurs services, et chaque série de tests peut nommer la sienne | [Situations](docs/fr/situations.md) |
| Réponses | Templates dans les corps et les en-têtes, constructeur visuel JSON/XML, données factices, mode Chaos (latence, taux d'erreur), server-sent events (délais, marque de fin, flux coupé) | [Réponses et templates](docs/fr/responses-and-templates.md) |
| Scripts | Un script Rhai en bac à sable par règle, autocomplétion au clavier, valeurs déterministes par graine, dates, aides JSON/XML | [Scripts Rhai](docs/fr/rhai-scripts.md) |
| Testeur de règle et conflits | Rejouer un brouillon de règle contre une requête capturée avec un verdict par condition ; avertissement quand une nouvelle règle en chevauche une autre | [Testeur de règle](docs/fr/rule-tester-and-conflicts.md) |
| Journal des requêtes | Les 200 dernières requêtes : mode, règle correspondante (ou aucune), statut, et la requête capturée pour le testeur de règle | [Journal des requêtes](docs/fr/request-log.md) |
| Appels vérifiés | Un test affirme que l'application a fait un appel, combien de fois et avec quoi, en Java ou en JavaScript | [Vérifier les appels](docs/fr/verify-calls.md) |
| Enregistrer et rejouer | Enregistrer ce que répond un service relayé, puis répondre aux mêmes requêtes sans lui | [Enregistrer et rejouer](docs/fr/record-and-replay.md) |
| Observation de trafic | Observer un service relayé et transformer ce qu'il renvoie vraiment en règles | [Observation de trafic](docs/fr/traffic-observation.md) |
| Test de disponibilité | Un test de connexion TCP vers le backend, jamais une requête HTTP | [Test de disponibilité](docs/fr/availability-check.md) |
| Sauvegardes | Rotation automatique avant chaque changement, restauration en un clic | [Sauvegardes](docs/fr/backups-and-restore.md) |
| Journal des modifications | Qui a modifié quel mock, et quand, avec les lignes qui changent ; s'exporte en lignes JSON | [Qui a modifié quoi](docs/fr/audit-log.md) |
| Mocks en fichiers | Des mocks relus et versionnés avec l'application : lus dans un dossier, suivis quand il change, vérifiés en CI | [Des mocks écrits dans des fichiers](docs/fr/mocks-as-files.md) |
| Administration | Import, export, réinitialisation, mode sombre | [Administration](docs/fr/administration.md) |
| Authentification | Connexion optionnelle par votre fournisseur d'identité (Keycloak, Entra ID, Okta, Google, GitLab…), rôles par groupe, super-admins | [Authentification](docs/fr/authentication.md) |
| Kafka (optionnel) | Les mêmes règles appliquées aux messages Kafka, avec un journal des messages et un simulateur | [Kafka](docs/fr/kafka-messaging.md) |
| Import de la description d'une API | Un document OpenAPI 3 ou Swagger 2, ou le WSDL d'un service SOAP, devient un service : une règle par opération et statut, avec un corps tiré de son exemple ou de son schéma | [Description d'API](docs/fr/api-description.md) |
| TCP brut (optionnel) | Réponses fixes à des protocoles binaires, reconnus par préfixe ou par expression régulière | [TCP brut](docs/fr/raw-tcp.md) |

Tous les guides : [docs/fr/index.md](docs/fr/index.md).

## Configuration

Tout se règle par des variables d'environnement ; aucune n'est obligatoire.

| Variable | Défaut | Rôle |
|---|---|---|
| `PORT` | `7342` | Port HTTP. |
| `BIND_ADDRESS` | `127.0.0.1` | Interface d'écoute. `0.0.0.0` (ou `::`) accepte les connexions distantes ; l'image de conteneur la fixe. |
| `ALLOWED_HOSTS` | *(vide)* | Noms d'hôte, séparés par des virgules, auxquels l'API de gestion répond, en plus de `localhost` et des adresses IP, auxquels elle répond toujours ; `*` pour tout nom. Vide, elle ne répond à aucun autre nom, sauf en écoute au-delà de la boucle locale avec l'authentification activée, où elle répond à tous. C'est ce qui empêche une page web d'atteindre l'API par un nom à elle (DNS rebinding). L'hôte d'`API_BASE_URL` est toujours accepté. |
| `DATA_PATH` | `./data` | Répertoire de `mock-config.yaml`, de ses `backups/`, de son journal `audit/` et des `files/` avec lesquels les règles répondent. |
| `MOCKS_DIR` | *(vide)* | Dossier de [mocks écrits dans des fichiers](docs/fr/mocks-as-files.md), lus à la place de la configuration de `DATA_PATH` ; l'interface et l'API n'en changent alors aucun. |
| `DISPOSABLE_DATA` | `false` | `true` signale dans `/api/health` que les données de ce serveur peuvent être effacées : la suite de bout en bout refuse tout serveur qui ne le signale pas, pour ne jamais remettre à zéro une configuration que quelqu'un garde. Ne jamais le fixer sur une instance dont les données comptent. |
| `STATIC_DIR` | *(l'interface intégrée au binaire)* | Un répertoire d'où servir l'interface à la place, pour développer l'interface ou en servir une version personnalisée. Un binaire construit sans l'interface lit `./frontend/dist`. |
| `RUST_LOG` | `mimicway=info` | Filtre des journaux, par exemple `mimicway=debug`. |
| `BACKUP_MAX_COUNT` | `5` | Sauvegardes conservées dans `{DATA_PATH}/backups/` avant rotation. |
| `BACKUP_MIN_INTERVAL_SECS` | `60` | Les changements qui arrivent moins de ce nombre de secondes après la dernière sauvegarde la partagent ; `0` sauvegarde chaque changement. |
| `MAX_CONFIG_BYTES` | `2097152` | Octets jusqu'où la configuration peut grandir, dans son fichier comme telle que l'API la donne (2 Mio) : 17 copies de ce fichier (lui-même, sa copie temporaire, 5 sauvegardes, 10 protégées) tiennent dans le volume de 64 Mio des manifestes Kubernetes, et un export revient en un seul import, dont l'API borne le corps à 2 Mio. |
| `MAX_SERVICES_PER_GROUP` | `100` | Services qu'un groupe peut contenir ; les services hors de tout groupe comptent ensemble. |
| `MAX_RULES_PER_GROUP` | `1000` | Règles de tous les services d'un groupe réunis (environ 400 Ko, un cinquième de `MAX_CONFIG_BYTES`). |
| `MAX_GROUPS_PER_USER` | `20` | Groupes qu'un même utilisateur peut administrer ; qui crée un groupe en est le premier administrateur. |
| `PROTECTED_BACKUP_MAX_COUNT` | `10` | Copies conservées dans `{DATA_PATH}/backups/protected/` par les réinitialisations complètes, les plus anciennes retirées d'abord. |
| `MAX_FILES_BYTES` | `20971520` | Octets des fichiers avec lesquels les règles répondent (20 Mio), de 10 Mio au plus chacun ; celui que ni une règle ni une sauvegarde ne nomme plus s'en va quand la place manque. |
| `AUDIT_MAX_BYTES` | `4194304` | Octets du [journal des modifications](docs/fr/audit-log.md), gardé dans `{DATA_PATH}/audit/` (4 Mio) : les entrées les plus anciennes partent en premier ; `0` n'en garde aucune, et 64 Kio sont le minimum. |
| `API_BASE_URL` | *(vide)* | Où l'interface appelle l'API quand elles sont servies depuis des origines différentes ; voir [Interface et API séparées](#interface-et-api-séparées). |
| `CORS_ALLOWED_ORIGINS` | *(vide)* | Origines, séparées par des virgules, autorisées à appeler l'API de gestion depuis un navigateur, en plus de l'origine de l'interface. Nécessaire seulement avec `API_BASE_URL`. Les services simulés répondent toujours à toute origine. |
| `MAX_REQUESTS_IN_FLIGHT` | `1024` | Requêtes traitées en même temps ; la suivante reçoit aussitôt 503 avec `Retry-After: 1` au lieu d'attendre. `/api/health` n'est jamais refusé. |
| `MAX_OPEN_STREAMS` | `256` | Réponses en server-sent events, ou envoyées lentement par le mode Chaos, ouvertes en même temps ; chacune garde sa connexion jusqu'à sa fin (dix minutes au plus). La suivante reçoit 503 avec `Retry-After: 1`. |
| `MAX_BUFFERED_BODY_SIZE` | `50331648` | Octets de corps de requête gardés en mémoire en même temps (48 Mio) par les services simulés, qui lisent jusqu'à 10 Mio pour évaluer leurs conditions, et par l'API de gestion ; au-delà, 503 aussitôt. Une requête relayée à son backend passe au fil de l'eau et ne compte pas. Laissez au processus environ trois fois cette valeur en mémoire (une requête avec un script garde son corps plus d'une fois), plus 20 Mio ; les manifestes Kubernetes lui donnent 256 Mio. |
| `LOGIN_FAILURES_PER_MINUTE` | `10` | Connexions échouées qu'une adresse peut faire d'affilée, rendues régulièrement sur une minute ; la tentative suivante reçoit 429 avec `Retry-After`. Une connexion compte pendant que le fournisseur la juge, puis plus si elle réussit. `0` : aucune limite. |
| `API_WRITES_PER_MINUTE` | `1200` | Appels de l'API de gestion autres que des lectures qu'un utilisateur connecté (une adresse, sans authentification) peut faire d'affilée, rendus régulièrement sur une minute ; le suivant reçoit 429 avec `Retry-After`. Les services simulés ou relayés ne sont jamais limités. `0` : aucune limite. |
| `TRUSTED_PROXIES` | *(vide)* | Adresses et plages, séparées par des virgules, des proxys inverses dont l'en-tête `X-Forwarded-For` est cru, pour ces deux limites. À renseigner derrière un ingress ou un proxy inverse : sinon, tous ceux qui passent par lui partagent une seule limite de connexions échouées. N'y nommez que les proxys, jamais une plage d'où des clients se connectent : qui est dans cette liste choisit l'adresse sous laquelle il est compté. |
| `PROXY_ALLOWED_TARGETS` | *(non fixée)* | Où les proxys peuvent se connecter : noms d'hôte (`api.example.com`), sous-domaines (`*.example.com`), adresses (`10.0.0.5`) et plages (`10.0.0.0/8`), séparés par des virgules, vérifiés sur les adresses auxquelles chaque relais et chaque test de disponibilité se connecte vraiment, après le DNS, et à l'enregistrement d'une cible. Les adresses lien-local et les points de métadonnées des clouds demandent une entrée à elles. Non fixée, toute cible est permise ; fixée mais vide, aucune. Voir le [modèle de sécurité](docs/fr/security.md#où-le-proxy-peut-se-connecter). |
| `PROXY_READ_TIMEOUT_SECS` | `120` | Plus long silence accepté d'un backend relayé entre deux lectures ; au-delà, le client reçoit 504. |
| `REDACT_HEADERS` | *(vide)* | Noms d'en-têtes supplémentaires (séparés par des virgules) dont les valeurs sont masquées dans les journaux, l'observation et les suggestions, en plus de `Authorization`, `Proxy-Authorization`, `Cookie`, `Set-Cookie`, `X-Api-Key`, `X-Auth-Token`, `X-Amz-Security-Token`. |
| `REQUEST_LOG_MAX_BODY_SIZE` | `16384` | Octets de chaque corps conservés dans le journal des requêtes. |
| `REQUEST_LOG_MAX_ENTRIES` | `200` | Entrées gardées dans le journal des requêtes, 10 000 au plus. |
| `TRAFFIC_OBSERVATION_MAX_BODY_SIZE` | `16384` | Octets de chaque corps conservés par l'observation de trafic. |
| `TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE` | `10485760` | Plus grand corps de requête ou de réponse (d'après son `Content-Length`) que l'observation de trafic met en mémoire pour capturer un échange ; les corps plus grands ou sans taille sont transmis au fil de l'eau et non observés. |
| `TRAFFIC_OBSERVATION_MAX_FAILED_CALLS` | `100` | Relais de services observés qui ont échoué (backend injoignable, délai dépassé, cible refusée) gardés avec leur requête, tous services observés confondus, à part des échanges ; le plus ancien laisse sa place. Un service en garde 20 au plus, son plus ancien laissant sa place, pour que les échecs de l'un ne chassent jamais ceux d'un autre. |
| `TRAFFIC_OBSERVATION_MAX_KEYS` | `200` | Chemins distincts (méthode et chemin, et opération SOAP) suivis en même temps, tous services observés confondus ; le moins récemment appelé laisse sa place. |
| `TRAFFIC_OBSERVATION_SAMPLES_PER_KEY` | `8` | Échanges conservés par chemin (par opération pour une adresse SOAP). |
| `TRAFFIC_OBSERVATION_MIN_SAMPLES` | `3` | Échanges d'une route (les chemins regroupés sous un même modèle) nécessaires avant qu'une règle soit suggérée. |
| `AUTH_ENABLED` | `false` | Active l'[authentification](docs/fr/authentication.md). On se connecte sur la page d'un fournisseur OpenID Connect (`OIDC_ISSUER`, `OIDC_CLIENT_ID` et `OIDC_REDIRECT_URI`), ou par un mot de passe que Keycloak juge (`KEYCLOAK_URL`, `KEYCLOAK_REALM` et `KEYCLOAK_CLIENT_ID`). Le serveur refuse de démarrer sans l'un ni l'autre, avec les deux, ou avec une partie d'un seul. |
| `OIDC_ISSUER` | *(vide)* | Adresse du fournisseur, en `https`, exactement comme la nomme son document de découverte. |
| `OIDC_CLIENT_ID` | *(vide)* | Client déclaré pour Mimicway chez le fournisseur. |
| `OIDC_CLIENT_SECRET` | *(vide)* | Son secret, quand le fournisseur en donne un. Sans lui, le fournisseur doit annoncer PKCE (`S256`). |
| `OIDC_REDIRECT_URI` | *(vide)* | Adresse de l'interface telle que les navigateurs l'ouvrent, en `https` (`https://mimicway.example.com/`). Déclarez la même chez le fournisseur. |
| `OIDC_SCOPES` | `openid profile` | Portées demandées, séparées par des espaces. `email` en fait partie par défaut quand il nomme la personne. |
| `OIDC_USERNAME_CLAIM` | `preferred_username` | Champ (claim) qui nomme une personne dans les groupes et dans `SUPER_ADMINS`. `email` n'est accepté que si le fournisseur dit que l'adresse est vérifiée. |
| `OIDC_GROUPS_CLAIM` | `groups` | Champ qui contient les groupes ou les rôles d'une personne chez le fournisseur. S'il commence par `/`, c'est un chemin dans les champs (`/realm_access/roles`). |
| `OIDC_SIGN_IN_GROUPS` | *(vide)* | Valeurs de ce champ, séparées par des virgules, dont une est nécessaire pour se connecter. Vide, toute personne que le fournisseur laisse entrer peut se connecter. |
| `OIDC_ADMIN_GROUPS` | *(vide)* | Valeurs de ce champ, séparées par des virgules, qui donnent tous les droits, en plus de `SUPER_ADMINS`. |
| `OIDC_CA_FILE` | *(vide)* | Fichier PEM de l'autorité qui a signé le certificat du fournisseur, quand elle n'est pas publique. |
| `OIDC_FORMER_ISSUER` | *(vide)* | L'émetteur que remplace `OIDC_ISSUER`, nécessaire quand il change : les noms de vos groupes peuvent être ceux d'autres personnes chez le nouveau fournisseur, relisez-les d'abord. |
| `KEYCLOAK_URL` | *(vide)* | URL de base que Mimicway utilise pour joindre Keycloak. |
| `KEYCLOAK_REALM` | *(vide)* | Realm. |
| `KEYCLOAK_CLIENT_ID` | *(vide)* | Client pour lequel les jetons doivent être émis (`azp` ou `aud`). |
| `KEYCLOAK_ISSUER` | *(URL du realm)* | `iss` attendu des jetons, quand Keycloak les émet sous une autre URL que `KEYCLOAK_URL` (derrière un proxy, par exemple). |
| `SUPER_ADMINS` | *(vide)* | Noms d'utilisateurs, séparés par des virgules, qui ont tous les droits, y compris réinitialiser et restaurer. |
| `SHOW_RESET_BUTTON` | `false` | Affiche le bouton de réinitialisation quand l'authentification est désactivée. Affichage seulement : le serveur décide qui peut réinitialiser. |
| `KAFKA_ENABLED` | `false` | Démarre le consommateur Kafka (binaire construit avec `messaging-kafka`). |
| `KAFKA_BROKERS` | *(vide)* | Brokers, séparés par des virgules. |
| `KAFKA_CONSUMER_GROUP` | `mimicway` | Groupe de consommateurs. |
| `KAFKA_LISTEN_TOPIC` | *(vide)* | Topic consommé. |
| `KAFKA_REPLY_TOPIC` | *(vide)* | Topic sur lequel la réponse simulée est publiée ; rien n'est publié s'il est vide. |
| `MESSAGE_LOG_TTL_MS` | `86400000` | Durée de conservation du journal des messages Kafka. |
| `MESSAGE_LOG_MAX_BODY_SIZE` | `16384` | Octets de chaque message conservés dans ce journal. |
| `TCP_MOCK_MAX_MESSAGE_SIZE` | `16384` | Plus grand message lu par un mock TCP brut (binaire construit avec `tcp-mock`). |

Une valeur invalide (un `BIND_ADDRESS` mal formé, l'authentification activée sans ses réglages) arrête le serveur au démarrage avec un message qui indique la variable à corriger, et le code de sortie 2.

## API de gestion

Tout est sous `/api`, en JSON à l'entrée comme à la sortie. Les messages d'erreur suivent l'en-tête `Accept-Language` de la requête (anglais par défaut, français disponible). Avec l'authentification activée, chaque route sauf `/api/health`, `/api/auth/status`, `/api/auth/login` et `/api/auth/validate` exige un jeton bearer ; voir [REVIEWING.md](REVIEWING.md#authorization-matrix) pour savoir qui peut appeler quoi.

| Méthode | Chemin | Rôle |
|---|---|---|
| GET | `/api/health` | Sonde de vivacité. |
| GET | `/api/version` | Version du serveur qui répond. |
| GET, PUT | `/api/config` | Configuration complète : lire (filtrée selon ce que l'appelant peut voir), remplacer. |
| POST | `/api/config/compare` | Ce qu'un fichier de configuration, entier ou partiel, changerait ici, groupe par groupe et service par service ; rien ne change. |
| DELETE | `/api/config/reset` | Supprimer tous les services et groupes (super-admin ; une sauvegarde protégée est conservée). |
| GET | `/api/config/backups` | Lister les sauvegardes (super-admin). |
| POST | `/api/config/restore/{file}` | Restaurer une sauvegarde (super-admin). |
| GET | `/api/audit`, `/api/audit/export` | Le [journal des modifications](docs/fr/audit-log.md) (super-admin) : une page, la plus récente en premier (`?limit=50&before={seq}`), ou tout le journal en lignes JSON. |
| GET | `/api/config/source` | Si les mocks viennent de [fichiers](docs/fr/mocks-as-files.md) et, pour un super-admin, ce qui y est faux. |
| POST | `/api/config/reload` | Relire ces fichiers (super-admin). |
| GET, POST | `/api/services` | Lister, créer des services hors groupe. |
| GET, PUT, DELETE | `/api/services/{name}` | Lire, remplacer, supprimer un service hors groupe. |
| GET, PUT, DELETE | `/api/groups/{group}/services/{name}` | La même chose pour un service d'un groupe. |
| PUT | `…/{name}/toggle` | Basculer entre mock et proxy. |
| POST | `…/{name}/ping` | Test de disponibilité TCP du backend. |
| PUT | `…/{name}/rules/reorder` | Réordonner les règles. |
| POST, DELETE | `…/{name}/observe` | Démarrer, arrêter l'observation de trafic. |
| GET, POST, DELETE | `…/{name}/recording` | Ce que contient un enregistrement et les règles qu'il deviendrait ; le commencer, l'abandonner. |
| PUT | `…/{name}/recording/fields` | Ce que deviennent les valeurs d'un champ : un genre de données factices, `kept` (gardées) ou `detected` (Mimicway décide). |
| POST | `…/{name}/recording/save` | Enregistrer en règles : `replace` remplace celles du service, `mock` répond avec elles. |
| POST | `…/{name}/drift` | Comparer ses règles avec [son vrai service](docs/fr/request-log.md#les-règles-sont-elles-encore-justes-) : statut, champs, types. |
| GET | `…/{name}/suggestions` | Règles suggérées à partir du trafic observé. |
| GET | `…/{name}/linked-backends` | Backends que désignent les réponses observées, et qui les sert. |
| GET | `…/{name}/hits` | Combien de requêtes chaque règle a prises, et combien aucune, depuis que le journal a été vidé. |
| GET, PUT | `…/{name}/state` | L'[état](docs/fr/service-state.md) du service, et ceux que ses règles nomment ; le fixer : `{"state": "start"}`. |
| GET | `…/{name}/collections` | Combien d'éléments contient chaque [collection](docs/fr/collections.md) du service ; `POST …/collections/reset` remet ceux du départ. |
| GET | `…/{name}/observed-calls` | Appels gardés par l'observation, relais en échec compris, le plus récent d'abord. |
| GET | `…/{name}/observed-calls/{id}` | Un appel gardé : sa requête, et sa réponse ou la raison de son absence. |
| GET | `/api/observation/status` | Services en cours d'observation. |
| POST | `/api/rule-test` | Tester un brouillon de règle contre une requête capturée. |
| POST | `/api/import/openapi` | Lire un document OpenAPI ou Swagger en brouillon de service ; rien n'est créé. |
| POST | `/api/import/wsdl` | Lire un WSDL 1.1, avec les fichiers qu'il importe, en brouillon de service ; rien n'est créé. |
| POST | `/api/files` | Garder un fichier avec lequel une règle répondra : ses octets sont le corps, et la réponse le nomme, `{"sha256": "…"}`. `GET /api/files/{sha256}` le rend. |
| POST | `/api/rule-conflicts` | Chevauchements entre un brouillon de règle et les autres règles du service. |
| POST | `/api/script/validate` | Compiler un script Rhai. |
| GET | `/api/logs` | Journal des requêtes (`?limit=`, filtré selon ce que l'appelant peut voir). |
| DELETE | `/api/logs` | Vide le journal et les compteurs de `…/hits`, pour les services que l'appelant peut voir. |
| POST | `/api/verify` | Compare les appels du journal à un nombre attendu, pour un test : [Vérifier ce que l'application a appelé](docs/fr/verify-calls.md). |
| GET, POST | `/api/groups` | Lister, créer des groupes. |
| GET, PUT, DELETE | `/api/groups/{name}` | Lire, modifier, supprimer un groupe. Une mise à jour garde ce qu'elle ne dit pas : admins, membres, tables, situations. |
| PUT | `/api/groups/{name}/members` | Fixer les administrateurs et les membres d'un groupe. |
| PUT | `/api/groups/{name}/tables` | Définir les [tables de données](docs/fr/data-tables.md) d'un groupe : `{"tables": [...]}`. |
| PUT | `/api/groups/{name}/situations` | Définir les [situations](docs/fr/situations.md) d'un groupe : `{"situations": [...]}`. |
| PUT | `/api/groups/{name}/situation` | En activer une, ou aucune : `{"situation": "bank-down"}`, `{"situation": null}`. |
| GET | `/api/situations` | La situation active de chaque groupe. |
| POST | `/api/auth/start`, `/api/auth/finish` | Connexion sur la page du fournisseur : l'adresse où aller, puis la session de qui en revient. |
| POST | `/api/auth/login`, `/api/auth/validate` | Connexion par un mot de passe Keycloak, vérification de jeton. |
| POST | `/api/auth/logout` | Terminer la session de l'appelant. |
| GET | `/api/auth/me`, `/api/auth/status` | Utilisateur courant, authentification activée ou non. |
| GET, POST | `/api/messaging/status`, `/api/messaging/logs`, `/api/messaging/simulate` | Kafka (fonctionnalité `messaging-kafka` ; journal et simulation : super-admin). |
| GET, POST, PUT, DELETE | `/api/tcp/status`, `/api/tcp/services[/{name}]` | Mocks TCP bruts (fonctionnalité `tcp-mock` ; super-admin). |

`…/{name}` désigne `/api/services/{name}` ou `/api/groups/{group}/services/{name}`. Un service d'un groupe n'est joignable que par la seconde forme.

## Templates et scripts

Un corps de réponse est fait de fragments. Dans un fragment `Template`, les accolades simples sont littérales (du JSON ou du XML ordinaire), et `{{ }}` contient une expression ; une valeur d'en-tête de réponse avec `{{` est aussi un template, comme les données de chaque server-sent event :

| Expression | Exemple de résultat |
|---|---|
| `{{path.siret}}`, `{{query.page}}`, `{{header.x-request-id}}` | Des valeurs de la requête |
| `{{body.customer/id}}`, `{{xpath.Envelope/Body/order/id}}` | Une valeur d'un corps JSON (JSON Pointer) ou d'un corps XML/SOAP (chemin sans préfixe d'espace de noms) |
| `{{path.siret \| first(9)}}` | `443061841` |
| `{{fake.Email}}` | Une donnée factice |
| `{{uuid}}`, `{{now_ms}}`, `{{now_iso}}`, `{{now_epoch}}`, `{{seq}}` | Des valeurs générées |
| `{{self_url}}` | L'adresse de la requête, sans ses paramètres |
| `{{state}}` | L'[état](docs/fr/service-state.md) dans lequel le service répond |
| `{{row.name}}` | La cellule de la ligne trouvée dans une [table de données](docs/fr/data-tables.md) |
| `{{script.total}}` | Une valeur renvoyée par le script de la règle |
| `{{"2026-12-31T10:00:00Z" \| epoch_seconds}}`, `{{now_iso \| date("yyyy-MM-dd")}}` | `1798711200`, la date du jour : une date ISO, écrite dans le template ou prise dans la requête, dans une autre unité ou un autre format |

Pipes : `lower`, `upper`, `trim`, `capitalize`, `first(n)`, `last(n)`, `substr(start, len)`, `default("x")`, `replace("a", "b")`, `prepend("x")`, `append("x")`, `length`, pour une date ISO 8601 `epoch_ms`, `epoch_seconds`, `epoch_minutes`, `date("dd/MM/yyyy HH:mm")`, et pour une valeur écrite dans un document `xml_text`, `xml_attr`, `cdata`, `json_string`, `json_value`.

La [langue des données fictives du service](docs/fr/services.md) détermine le format de `FirstName`, `LastName`, `StreetName`, `City`, `Postcode`, `FullAddress`, `PhoneNumber`, `Iban`. Types de données factices : `Email`, `CompanyName`, `DatePast`, `DateFuture`, `TimestampMs`, `BoolRandom`, `LoremSentence`, et des formats français (`PhoneNumberFR`, `CityFR`, `PostcodeFR`, `FullAddressFR`, `CountryFR`, `IbanFR`, `Siren`, `Siret`). Le constructeur visuel ajoute les entiers dans une plage (`Integer{min,max}`).

Une règle peut aussi exécuter un script [Rhai](https://rhai.rs) qui lit la requête et renvoie une valeur ou un objet utilisé par le template. En plus du langage lui-même, il dispose de `random_int`, `seeded_int`, `seeded_pick` (même entrée, même réponse), `uuid`, `fake`, `now_ms`, `now_iso`, `year`, `date_now`, `date_past`, `date_future`, `parse_date`, `parse_json`, `to_json`, `parse_xml_items`, `xml_element`, et `xml_text`, `xml_attr`, `cdata`, `json_string` pour échapper une valeur selon l'endroit où elle tombe. Les scripts s'exécutent dans un bac à sable : aucun accès aux fichiers ni au réseau, pas d'`eval` ; une exécution dispose d'au plus 10 000 opérations, 500 ms, 16 Mio de mémoire, 64 variables à la fois et 32 niveaux d'appel, et chaque valeur d'au plus 1 Mio de texte, 1 000 éléments de tableau et 500 entrées d'objet. Un script qui atteint une limite s'arrête sur une erreur qui la nomme. Référence complète avec exemples : [Scripts Rhai](docs/fr/rhai-scripts.md).

## Déploiement

### Conteneur

Le [Dockerfile](Dockerfile) construit l'interface, l'intègre au binaire, et copie ce fichier unique dans une image vide par ailleurs (`scratch` : ni système d'exploitation, ni shell), exécutée par un utilisateur non privilégié (uid 1000). L'image écoute sur toutes les interfaces (`BIND_ADDRESS=0.0.0.0`) et garde ses données dans `/data` : montez-y un volume.

[compose.yaml](compose.yaml) le démarre avec Docker Compose, sur cette machine seulement, avec un volume pour ses données, un système de fichiers qu'il ne peut pas écrire ailleurs, aucune capacité Linux et des bornes de mémoire et de processeur. Dans un dossier qui contient ce fichier :

```bash
docker compose up --detach   # puis http://localhost:7342
```

### Kubernetes

Le chart Helm ([charts/mimicway](charts/mimicway/values.yaml)) est publié avec chaque version, signé comme l'image, et installe cette image :

```bash
helm install mimicway oci://ghcr.io/eoth/charts/mimicway --version 0.6.0 --namespace mimicway --create-namespace \
  --set auth.openid.issuer=https://keycloak.example.com/realms/my-realm \
  --set auth.openid.clientId=mimicway --set auth.openid.redirectUri=https://mimicway.example.com/
```

L'authentification est activée, et le pod ne peut se connecter à rien d'autre que la résolution de noms : `networkPolicy.egress` ouvre le chemin vers votre fournisseur d'identité et vers les backends que vous relayez, `ingress` la route vers l'interface, en TLS. Sur un cluster à soi, `--set auth.enabled=false` suffit. [k8s/README.md](k8s/README.md#with-helm) (en anglais) montre un exemple de chacun.

Sans Helm, [k8s/](k8s/) contient une base Kustomize (un Deployment à une seule réplique avec un système de fichiers racine en lecture seule, sans élévation de privilèges, sans aucune capacité ni jeton de compte de service, un PersistentVolumeClaim, un Service, une NetworkPolicy qui refuse les sorties réseau hors résolution de noms) et trois overlays : un `Ingress` standard ou Gloo Edge, tous deux en TLS, et `local`, sans routage ni authentification, pour un cluster à soi. La base active l'authentification : renseignez d'abord ceux de votre fournisseur d'identité, sinon Mimicway refuse de démarrer. Voir [k8s/README.md](k8s/README.md) (en anglais).

```bash
cd k8s/ingress
kustomize edit set image mimicway=<registry>/mimicway:<version>
kubectl create namespace mimicway
kubectl -n mimicway create secret tls mimicway-tls --cert=tls.crt --key=tls.key
kubectl apply -k .
```

Mimicway doit être servi depuis la racine d'un hôte, et par une seule réplique : la configuration vit dans un seul fichier sur un seul volume.

### Interface et API séparées

Par défaut, l'interface appelle l'API sur sa propre origine (`/api/...`), ce qui fonctionne dès qu'un même Mimicway sert les deux. Si votre ingress route l'API vers une autre origine, fixez sur l'instance qui sert l'interface :

```bash
API_BASE_URL=https://mimicway-api.example.com
```

et sur l'instance qui sert l'API :

```bash
CORS_ALLOWED_ORIGINS=https://mimicway.example.com
```

L'interface lit `API_BASE_URL` au démarrage depuis `GET /runtime-config.json`, si bien qu'une même image sert tous les environnements sans reconstruction. Vérifiez-le avec `curl https://mimicway.example.com/runtime-config.json`.

### Derrière un proxy

Mimicway ne termine pas TLS ; placez-le derrière votre proxy inverse ou votre ingress habituel. Quand l'authentification est activée, utilisez HTTPS de bout en bout pour l'interface, puisqu'elle envoie des mots de passe à `/api/auth/login`.

## Sauvegardes

Avant un changement, le `mock-config.yaml` précédent est copié dans `{DATA_PATH}/backups/` (les `BACKUP_MAX_COUNT` derniers sont conservés). Les changements qui arrivent en rafale partagent une seule copie, prise avant le premier d'entre eux : un changement ne sauvegarde que si la dernière sauvegarde a `BACKUP_MIN_INTERVAL_SECS` secondes (60 par défaut), pour qu'une action qui envoie plusieurs requêtes, comme la fusion d'un import, ne chasse pas les copies plus anciennes. Remplacer toute la configuration (restauration, import qui remplace) sauvegarde toujours d'abord. Un changement qui laisse la configuration telle quelle n'écrit rien, et une copie identique à la plus récente n'est pas refaite. Une réinitialisation complète écrit plutôt sa copie dans `backups/protected/`, gardée 30 jours quelle que soit la rotation ; les `PROTECTED_BACKUP_MAX_COUNT` plus récentes sont conservées. Un changement qui ferait grandir la configuration au-delà d'une limite (`MAX_CONFIG_BYTES`, `MAX_SERVICES_PER_GROUP`, `MAX_RULES_PER_GROUP`, `MAX_GROUPS_PER_USER`) est refusé avec 409 et un message qui nomme la limite ; une configuration qui en dépasse déjà une peut encore être modifiée et réduite, et la restauration d'une sauvegarde n'est jamais refusée. Les changements s'appliquent immédiatement en mémoire et atteignent le disque en arrière-plan ; sur `SIGTERM` ou Ctrl+C, le serveur termine l'écriture avant de s'arrêter.

Restaurez depuis l'interface (bouton Sauvegardes, super-admins), ou à la main : arrêtez Mimicway, copiez une sauvegarde par-dessus `mock-config.yaml`, puis redémarrez-le.

## Fonctionnalités optionnelles

Les deux sont exclues de la compilation par défaut : leur code et leurs dépendances ne sont pas dans le binaire standard.

- **Kafka** (`cargo build --release --features messaging-kafka`, nécessite cmake, une chaîne de compilation C et, sous Linux, les en-têtes de libcurl (`libcurl4-openssl-dev`) pour construire librdkafka) : consomme `KAFKA_LISTEN_TOPIC`, compare chaque message aux mêmes règles et templates que le HTTP (scripts exceptés), publie éventuellement la réponse, tient un journal des messages et propose un simulateur dans l'interface. Voir [Kafka](docs/fr/kafka-messaging.md).
- **TCP brut** (`--features tcp-mock`) : écoute sur les ports que vous déclarez, sur la même interface que le HTTP (`BIND_ADDRESS`), et répond à chaque message par des octets fixes, choisis par préfixe hexadécimal ou par expression régulière. Pas de mode relais : un mock TCP ne se connecte jamais nulle part. La configuration vit dans `{DATA_PATH}/tcp-config.yaml`. Avec l'authentification, seuls les super-admins voient et modifient les mocks TCP : ils n'appartiennent à aucun groupe. Voir [TCP brut](docs/fr/raw-tcp.md).

## Développement

```bash
cargo test                               # tests unitaires et d'intégration Rust
cargo test --features tcp-mock
cargo clippy --all-targets -- -D warnings
cd frontend && npm test                  # Vitest
cd frontend && npm run test:e2e          # Playwright, contre un Mimicway lancé sur :7342
bash scripts/check-api-tour.sh           # l'API en six étapes, contre target/debug/mimicway sur un port libre
cd frontend && npm run docs:demo         # la démo en haut de cette page, depuis un Mimicway sur :7342 (demande Pillow)
```

Pour travailler sur l'interface avec rechargement à chaud, lancez le binaire, puis `cd frontend && npm run dev` et ouvrez <http://localhost:5173>. `build.rs` intègre `frontend/dist` quand il existe ; `cargo build` sans interface construite donne un binaire qui sert `STATIC_DIR` (`./frontend/dist` par défaut).

La CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)) vérifie le formatage, clippy et les tests avec chaque fonctionnalité, les tests et la construction de l'interface, la suite de bout en bout contre le vrai binaire, `cargo-deny`, `npm audit`, une construction d'image analysée par Trivy, et une recherche de secrets ; chaque job tourne quand un fichier qu'il vérifie change, et une modification de la documentation ne lance que les contrôles de documentation et la recherche de secrets, plus le job Rust pour [l'API en six étapes](docs/fr/api-tour.md), dont il exécute les commandes.

Plan du code ([ARCHITECTURE.md](ARCHITECTURE.md), en anglais, explique comment les parties travaillent ensemble) :

```
src/
  main.rs       démarrage, erreurs de configuration, arrêt propre
  lib.rs        les modules ci-dessous, en bibliothèque pour le binaire et les cibles de fuzzing
  server/       routeur Axum, API de gestion, interception, garde navigateur, journaux, observation, suggestions
  engine/       matcher, proxy, moteur de templates, bac à sable Rhai
  auth/         connexion (OpenID Connect, mot de passe Keycloak), sessions, jetons d'API, middleware, rôles
  store/        persistance YAML, écriture différée, sauvegardes
  models/       schéma de configuration
  settings.rs   réglages lus dans les variables d'environnement
  i18n.rs       catalogues des messages du serveur
  messaging/    Kafka (fonctionnalité messaging-kafka)
  tcp/          mocks TCP bruts (fonctionnalité tcp-mock)
frontend/       interface Svelte 5, tests Vitest et Playwright
k8s/            manifestes Kubernetes
examples/       configurations et packs prêts à importer
```

### Traductions

L'anglais est la langue source : chaque message est écrit une fois, en anglais, dans le code. Chaque autre langue est un catalogue indexé par le texte anglais : [frontend/src/locales/fr.json](frontend/src/locales/fr.json) pour l'interface, [src/locales/fr.json](src/locales/fr.json) pour les messages de l'API. Des tests extraient chaque message du code et échouent quand un catalogue en oublie un, en garde un inutilisé ou perd un paramètre ; une exécution en pseudo-langue échoue sur tout texte de l'interface resté non traduit. Pour ajouter une langue, ajoutez les deux catalogues et déclarez la langue dans `frontend/src/lib/i18n.svelte.js` et `src/i18n.rs`. La documentation existe en anglais (`docs/en/`, `README.md`) et en français (`docs/fr/`, `README.fr.md`), avec les mêmes pages, titres et captures dans chaque langue ; la CI le vérifie.

## Dépannage

| Symptôme | Solution |
|---|---|
| Un mock répond 404 | L'URL doit commencer par le nom du service (`/{name}/...`), et par le code du groupe pour un service groupé. La page du service affiche l'URL exacte. |
| Le formulaire refuse un nom qui commence par `api` | Choisissez un [nom de service](docs/fr/services.md) comme `commandes`. Le chemin d'écoute peut commencer par `/api`. |
| Une méthode ou un sous-chemin n'est pas simulé | Les méthodes appartiennent aux règles : ajoutez une règle pour cette méthode et ce sous-chemin. |
| L'interface affiche une page blanche | Le binaire a été construit avant l'interface : construisez l'interface, puis à nouveau le binaire, ou pointez `STATIC_DIR` sur `frontend/dist` (un chemin absolu sous Windows). Le journal de démarrage indique d'où vient l'interface. |
| Le port 7342 est déjà utilisé | Fixez `PORT`, ou arrêtez l'autre processus. |
| D'autres machines n'atteignent pas Mimicway | Il écoute sur `127.0.0.1` par défaut : fixez `BIND_ADDRESS=0.0.0.0` (et activez l'authentification, sauf sur un réseau de confiance). |
| 403 « Requête inter-sites refusée » | L'interface est servie depuis une autre origine : ajoutez-la à `CORS_ALLOWED_ORIGINS`. |
| 503 « Mimicway is handling too many requests at once » | `MAX_REQUESTS_IN_FLIGHT`, `MAX_BUFFERED_BODY_SIZE` ou `MAX_OPEN_STREAMS` est atteint (le journal dit lequel, au plus toutes les 10 secondes) : réessayez, ou relevez la limite avec la mémoire qu'elle demande. |
| 429 « Trop de connexions échouées » ou « Trop de modifications en peu de temps » | `LOGIN_FAILURES_PER_MINUTE` ou `API_WRITES_PER_MINUTE` est atteint : attendez les secondes indiquées, ou relevez la limite. Si cela arrive à des personnes qui n'ont rien fait, elles partagent l'adresse d'un proxy inverse : nommez-le dans `TRUSTED_PROXIES` (le journal dit quand cela semble être le cas). |
| 408 « The request body arrived too slowly » | Un corps de requête doit arriver à 16 Kio/s en moyenne après 10 secondes, et les en-têtes en 10 secondes. Ces bornes empêchent un client de garder des connexions en envoyant lentement. |
| 403 « ce Mimicway ne répond pas au nom … » | Appelez-le via `localhost` ou une adresse IP, ou ajoutez ce nom à `ALLOWED_HOSTS`. |
| Personne ne peut se connecter : « Service d'authentification indisponible » | Le journal du serveur dit pourquoi le fournisseur est inutilisable : son adresse nomme un autre émetteur (une barre oblique finale suffit), le secret du client est faux, son certificat vient d'une autorité à donner dans `OIDC_CA_FILE`, ou le réseau arrête le serveur en chemin. |
| Connexion refusée alors que le mot de passe est bon | Keycloak émet les jetons sous une autre URL que `KEYCLOAK_URL`, ou pour un autre client : fixez `KEYCLOAK_ISSUER`, vérifiez `KEYCLOAK_CLIENT_ID` (le journal du serveur nomme la cause). |
| `link.exe not found` sous Windows | Installez les Visual Studio Build Tools avec la charge de travail C++. |
| La compilation Kafka échoue sous Windows avec une erreur de longueur de chemin | Fixez `CARGO_TARGET_DIR` à un chemin court comme `C:\lm-target`. |

## Projet

- [ROADMAP.md](ROADMAP.md) : ce qui est prévu, et dans quel ordre.
- [ARCHITECTURE.md](ARCHITECTURE.md) : comment Mimicway est construit (en anglais).
- [MIGRATING.md](MIGRATING.md) : mettre à jour une installation, depuis lightMock ou au-delà d'un changement qui demande une action de votre part.
- [CHANGELOG.md](CHANGELOG.md) : les changements par version.
- [SECURITY.md](SECURITY.md) : versions prises en charge et signalement privé des vulnérabilités.
- [CONTRIBUTING.md](CONTRIBUTING.md) : proposer un changement, lancer les vérifications et ajouter une langue ; [code de conduite](CODE_OF_CONDUCT.md).
- [GOVERNANCE.md](GOVERNANCE.md) : qui décide quoi, et comment (en anglais).
- Licence : [MIT](LICENSE).

Ces documents de projet sont en anglais.
