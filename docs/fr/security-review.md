[English](../en/security-review.md)

# Le dossier du relecteur sécurité

Une page pour qui doit approuver Mimicway : les questions habituelles, une réponse courte, et où la vérifier. La CI tient conformes au code le tableau des droits, les noms des flux et des réglages, et les valeurs par défaut qui sont des nombres ; elle joue aussi les commandes de cette page telles qu'elles sont écrites. Le [modèle de sécurité](security.md) détaille chaque point, et [REVIEWING.md](../../REVIEWING.md) (en anglais) guide une lecture du code.

## Questions et réponses

| Question | Réponse | Preuve |
|---|---|---|
| Qu'est-ce que c'est ? | Un serveur qui répond à la place des services qu'une application appelle (des mocks), ou qui relaie vers eux. Un seul binaire, sans base de données, sans compte, sans serveur d'éditeur. Licence MIT. | [ARCHITECTURE.md](../../ARCHITECTURE.md), [LICENSE](../../LICENSE) |
| Faut-il l'exposer au trafic de production ? | Non. C'est un outil de développement et de test. | [Liste de durcissement](security.md#liste-de-durcissement) |
| Quelles données contient-il ? | Sur le disque, la configuration : services, règles, réponses, noms des membres des groupes, et le journal de qui les a modifiés. En mémoire seulement, les 200 dernières requêtes, ce que les applications créent dans les collections d'un service, et les appels des services que quelqu'un a choisi d'observer ou d'enregistrer. Une règle tirée de ce qui a été observé ou enregistré contient des morceaux des réponses observées, et se trouve alors sur le disque ; l'observation automatique, inactive tant qu'un utilisateur ne l'active pas pour un service, enregistre seule de telles règles. | [Données](security.md#données) |
| Contient-il des données personnelles ? | Les noms d'utilisateur des groupes, et ce que porte le trafic de test : en mémoire jusqu'à son remplacement ou l'arrêt de Mimicway, et sur le disque dans les règles tirées de réponses observées ou enregistrées, sauvegardes comprises. Utilisez des données de test. | [Données](security.md#données) |
| Garde-t-il des secrets ? | Les en-têtes d'identification habituels, et ceux que vous listez dans `REDACT_HEADERS`, sont remplacés par `[redacted]` avant toute conservation. Un secret dans une URL, un corps ou un autre en-tête est gardé tel quel, avec la requête. Un secret saisi dans une réponse, un script ou l'adresse d'une cible est enregistré en clair dans le fichier de configuration. | `src/server/redaction.rs` |
| Les données sont-elles chiffrées ? | Pas par Mimicway : chiffrez le disque, et placez un ingress avec TLS devant. Ses appels HTTPS sortants vérifient les certificats. | [Limites connues](security.md#limites-connues) |
| Où écrit-il ? | Dans `DATA_PATH` seulement. Il ne lance aucun programme et n'installe rien. | `scripts/syscall-trace.mjs`, joué par la CI sur les appels système de ses tests de bout en bout |
| À quoi se connecte-t-il ? | [Cette liste](#flux-sortants) : les cibles que donnent ses utilisateurs, votre fournisseur d'identité, vos brokers Kafka. Tant que l'observation automatique est active pour un service, aussi les adresses que ce service nomme dans ses réponses. `PROXY_ALLOWED_TARGETS` borne toutes les cibles. Ni télémétrie, ni recherche de mise à jour. | `mimicway report`, sur votre propre instance |
| Qui se connecte, et avec quoi ? | Personne par défaut. Le binaire n'écoute alors que sur cette machine (`127.0.0.1`) ; l'image de conteneur et les manifestes Kubernetes écoutent sur toutes les interfaces du conteneur. Partagé : activez `AUTH_ENABLED`, et chacun se connecte sur la page de votre fournisseur d'identité (OpenID Connect), second facteur compris. | [Authentification](authentication.md) |
| Les services mockés sont-ils protégés aussi ? | Non. `AUTH_ENABLED` protège l'interface et l'API de gestion. Les services mockés et relayés répondent à quiconque atteint le port : ils portent les identifiants des applications elles-mêmes. Restreignez ce port par le réseau. | [Ce qu'il expose](security.md#ce-quil-expose) |
| Qui peut faire quoi ? | [Le tableau plus bas](#qui-peut-appeler-quoi) : membres, admins de groupe, super-admins. | `src/server/api/access_tests.rs` appelle chaque route avec chaque rôle |
| Qu'écrit-il dans ses journaux ? | Ses propres événements et erreurs, sur la sortie standard, sans corps ni identifiants. Qui a modifié quoi est dans un journal à part, sur le disque. | [Qui a modifié quoi](audit-log.md), `src/server/api/audit/tests.rs` appelle chaque route qui modifie quelque chose |
| Et si quelqu'un l'inonde ? | Requêtes, corps, flux, connexions et données enregistrées sont tous plafonnés : [les réglages](#réglages-et-valeurs-par-défaut). | `src/server/limits.rs`, `src/server/rate_limits.rs` |
| Un script écrit par un utilisateur peut-il s'échapper ? | Il n'a ni fichier, ni réseau, ni `eval`, et s'arrête à des limites fixes de temps, de mémoire et d'opérations. | `src/engine/script.rs` |
| Comment se met-il à jour ? | À la main : un nouveau binaire ou une nouvelle image. Rien ne se télécharge tout seul. Suivez les versions du dépôt pour être prévenu. | [CHANGELOG.md](../../CHANGELOG.md) |
| Comment les vulnérabilités sont-elles traitées ? | Signalées en privé, corrigées dans la dernière version, publiées avec la version qui les corrige. Au mieux, sans contrat. | [SECURITY.md](../../SECURITY.md) |
| Comment vérifier un téléchargement ? | Signature, somme de contrôle et provenance ; les binaires Linux se recompilent à l'octet près. | [Vérifier un téléchargement](#vérifier-un-téléchargement-sans-accès-au-réseau), [le recompiler](../../SECURITY.md#rebuilding-a-release) |
| De quoi est-il fait ? | <!-- crates:start -->153<!-- crates:end --> crates tierces dans la compilation Linux par défaut, sous licence permissive, sauf une sous MPL-2.0 (`smartstring`), utilisée sans modification ; la liste est dans le binaire. | [La lire](#ce-que-le-binaire-dit-de-lui-même), `scripts/crate-budget.mjs`, [deny.toml](../../deny.toml) |
| Des vulnérabilités connues le concernent-elles ? | La CI échoue sur tout avis publié contre une dépendance, sauf s'il est listé avec sa raison : [la liste](#avis-qui-ne-sappliquent-pas). | `.github/workflows/ci.yml`, job `supply-chain` |
| Comment le retirer ? | L'arrêter, supprimer le binaire et `DATA_PATH`. | |
| Qui le maintient ? | Un petit projet open source, sans entreprise ni audit externe derrière lui. | [GOVERNANCE.md](../../GOVERNANCE.md) |

## Flux sortants

Ce qui borne chacun (délais, redirections, refus) est dans [le modèle de sécurité](security.md#chaque-flux-réseau-sortant).

<!-- flows:start -->
| Flux | Déclencheur | Destination |
|---|---|---|
| Test de disponibilité | Un utilisateur clique sur « Tester la cible » | La `real_target_url` de ce service, dans `PROXY_ALLOWED_TARGETS` quand elle est fixée |
| Proxy | Une requête matche un service en mode proxy, ou une règle avec `action: proxy` | La `real_target_url` de ce service, jamais un autre hôte, dans `PROXY_ALLOWED_TARGETS` quand elle est fixée ; sans cette liste, à travers le proxy HTTP que nomment `HTTP_PROXY`, `HTTPS_PROXY` ou `ALL_PROXY`, si l'exploitant en fixe un |
| Comparaison | Quelqu'un qui voit un service mocké clique sur « Comparer avec le vrai service » | La `real_target_url` de ce service, comme pour le proxy |
| Rappels | Une règle mockée qui a des [rappels](callbacks.md) a répondu | L'adresse écrite dans la règle, ou donnée par la requête à laquelle elle a répondu, dans `PROXY_ALLOWED_TARGETS` quand elle est fixée ; sans cette liste, partout sauf les adresses de lien local et de métadonnées du cloud, et, pour une adresse donnée par la requête, sauf la boucle locale quand Mimicway écoute au-delà de sa machine ; jamais à travers un proxy HTTP |
| Résolution de la cible | Enregistrer une cible de proxy nouvelle ou changée quand `PROXY_ALLOWED_TARGETS` est fixée ; en observation automatique, une réponse qui nomme une adresse qu'aucun service n'atteint, avant qu'un service soit créé devant elle | Le résolveur DNS du système, pour le nom de la cible |
| Fournisseur d'identité | `AUTH_ENABLED=true` seulement | `OIDC_ISSUER` et les adresses que nomme son document de découverte, en HTTPS ; ou `KEYCLOAK_URL`, jamais un autre hôte ; par le proxy HTTP que nomme `HTTP_PROXY`, `HTTPS_PROXY` ou `ALL_PROXY`, si l'opérateur en règle un |
| Kafka | Compilé avec `--features messaging-kafka` **et** `KAFKA_ENABLED=true` | `KAFKA_BROKERS`, et les brokers que nomme leur cluster |
<!-- flows:end -->

## Qui peut appeler quoi

Les listes (`GET /api/services`, `/api/config`, `/api/logs`…) ne montrent que ce à quoi l'appelant a accès. Sans authentification, quiconque atteint Mimicway est super-admin. Les appels à `/api/services/{name}` concernent les services hors de tout groupe. Certains appels demandent plus selon ce qu'ils portent ; [REVIEWING.md](../../REVIEWING.md#authorization-matrix) dit quand.

<!-- access:start -->
| Qui peut, authentification activée | Appels |
|---|---|
| N'importe qui, sans jeton | `POST /api/auth/finish`<br>`POST /api/auth/login`<br>`POST /api/auth/start`<br>`GET /api/auth/status`<br>`POST /api/auth/validate`<br>`GET /api/health` |
| Tout utilisateur connecté | `POST /api/auth/logout`<br>`GET /api/auth/me`<br>`GET /api/config`<br>`POST /api/config/compare`<br>`GET /api/config/source`<br>`POST /api/files`<br>`GET /api/files/{sha256}`<br>`GET, POST /api/groups`<br>`POST /api/import/openapi`<br>`POST /api/import/wsdl`<br>`DELETE, GET /api/logs`<br>`GET /api/messaging/status`<br>`GET /api/observation/status`<br>`POST /api/rule-conflicts`<br>`POST /api/rule-explanation`<br>`POST /api/rule-test`<br>`POST /api/runtime/reset`<br>`POST /api/script/validate`<br>`GET /api/services`<br>`GET /api/situations`<br>`POST /api/verify`<br>`GET /api/version` |
| Membres et admins du groupe, super-admins | `GET, PUT /api/groups/{group}/services/{name}`<br>`GET /api/groups/{group}/services/{name}/collections`<br>`POST /api/groups/{group}/services/{name}/collections/reset`<br>`POST /api/groups/{group}/services/{name}/drift`<br>`GET /api/groups/{group}/services/{name}/hits`<br>`GET /api/groups/{group}/services/{name}/linked-backends`<br>`DELETE, POST /api/groups/{group}/services/{name}/observe`<br>`GET /api/groups/{group}/services/{name}/observed-calls`<br>`GET /api/groups/{group}/services/{name}/observed-calls/{id}`<br>`POST /api/groups/{group}/services/{name}/ping`<br>`DELETE, GET, POST /api/groups/{group}/services/{name}/recording`<br>`PUT /api/groups/{group}/services/{name}/recording/fields`<br>`POST /api/groups/{group}/services/{name}/recording/save`<br>`PUT /api/groups/{group}/services/{name}/rules/reorder`<br>`GET, PUT /api/groups/{group}/services/{name}/state`<br>`GET /api/groups/{group}/services/{name}/suggestions`<br>`PUT /api/groups/{group}/services/{name}/toggle`<br>`GET /api/groups/{name}`<br>`PUT /api/groups/{name}/situation` |
| Admins du groupe, super-admins | `POST /api/groups/{group}/services/{name}/observe/undo`<br>`DELETE, PUT /api/groups/{name}`<br>`PUT /api/groups/{name}/members`<br>`PUT /api/groups/{name}/situations`<br>`PUT /api/groups/{name}/tables`<br>`POST /api/services` dans un groupe |
| Super-admins | `GET /api/audit`<br>`GET /api/audit/export`<br>`PUT /api/config`<br>`GET /api/config/backups`<br>`POST /api/config/reload`<br>`DELETE /api/config/reset`<br>`POST /api/config/restore/{filename}`<br>`DELETE /api/groups/{group}/services/{name}`<br>`GET /api/messaging/logs`<br>`POST /api/messaging/simulate`<br>`POST /api/services`<br>`DELETE, GET, PUT /api/services/{name}`<br>`GET /api/services/{name}/collections`<br>`POST /api/services/{name}/collections/reset`<br>`POST /api/services/{name}/drift`<br>`GET /api/services/{name}/hits`<br>`GET /api/services/{name}/linked-backends`<br>`DELETE, POST /api/services/{name}/observe`<br>`POST /api/services/{name}/observe/undo`<br>`GET /api/services/{name}/observed-calls`<br>`GET /api/services/{name}/observed-calls/{id}`<br>`POST /api/services/{name}/ping`<br>`DELETE, GET, POST /api/services/{name}/recording`<br>`PUT /api/services/{name}/recording/fields`<br>`POST /api/services/{name}/recording/save`<br>`PUT /api/services/{name}/rules/reorder`<br>`GET, PUT /api/services/{name}/state`<br>`GET /api/services/{name}/suggestions`<br>`PUT /api/services/{name}/toggle`<br>`GET, POST /api/tcp/services`<br>`DELETE, PUT /api/tcp/services/{name}`<br>`GET /api/tcp/status`<br>`GET, POST /api/tokens`<br>`DELETE /api/tokens/{name}` |
<!-- access:end -->

Un script se connecte avec un [jeton d'API](authentication.md#jetons-dapi) au lieu de celui d'une personne. Ce que chaque portée permet, par rapport au tableau ci-dessus :

<!-- tokens:start -->
| Portée | Ce qu'elle permet |
|---|---|
| `read` | Ce qu'un membre de ses groupes peut lire, par `GET`, et par `POST /api/auth/logout`, `POST /api/config/compare`, `POST /api/import/openapi`, `POST /api/import/wsdl`, `POST /api/rule-conflicts`, `POST /api/rule-explanation`, `POST /api/rule-test`, `POST /api/script/validate`, `POST /api/verify` |
| `write` | Ce que peut faire un admin de ses groupes, sauf `DELETE /api/groups/{name}`, `POST /api/groups`, `PUT /api/groups/{name}/members`, `PUT /api/groups/{name}` |
| `admin` | Ce que peut faire un super-admin, sauf `DELETE /api/tokens/{name}`, `GET /api/tokens`, `POST /api/tokens` |
<!-- tokens:end -->

## Réglages et valeurs par défaut

Chaque variable d'environnement lue, avec sa valeur quand elle n'est pas fixée ; `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` et `NO_PROXY` sont lues aussi, pour les appels sortants. Le rôle de chacune est dans [le README](../../README.fr.md#configuration).

<!-- settings:start -->
| Variable | Défaut |
|---|---|
| `PORT` | `7342` |
| `BIND_ADDRESS` | `127.0.0.1` |
| `ALLOWED_HOSTS` | *(vide)* |
| `DATA_PATH` | `./data` |
| `MOCKS_DIR` | *(vide)* |
| `DISPOSABLE_DATA` | `false` |
| `STATIC_DIR` | *(l'interface intégrée au binaire)* |
| `RUST_LOG` | `mimicway=info` |
| `BACKUP_MAX_COUNT` | `5` |
| `BACKUP_MIN_INTERVAL_SECS` | `60` |
| `MAX_CONFIG_BYTES` | `2097152` |
| `MAX_SERVICES_PER_GROUP` | `100` |
| `MAX_RULES_PER_GROUP` | `1000` |
| `MAX_GROUPS_PER_USER` | `20` |
| `PROTECTED_BACKUP_MAX_COUNT` | `10` |
| `MAX_FILES_BYTES` | `20971520` |
| `AUDIT_MAX_BYTES` | `4194304` |
| `API_BASE_URL` | *(vide)* |
| `CORS_ALLOWED_ORIGINS` | *(vide)* |
| `MAX_REQUESTS_IN_FLIGHT` | `1024` |
| `MAX_OPEN_STREAMS` | `256` |
| `MAX_BUFFERED_BODY_SIZE` | `50331648` |
| `LOGIN_FAILURES_PER_MINUTE` | `10` |
| `API_WRITES_PER_MINUTE` | `1200` |
| `TRUSTED_PROXIES` | *(vide)* |
| `PROXY_ALLOWED_TARGETS` | *(non fixée)* |
| `PROXY_READ_TIMEOUT_SECS` | `120` |
| `REDACT_HEADERS` | *(vide)* |
| `REQUEST_LOG_MAX_BODY_SIZE` | `16384` |
| `REQUEST_LOG_MAX_ENTRIES` | `200` |
| `TRAFFIC_OBSERVATION_MAX_BODY_SIZE` | `16384` |
| `TRAFFIC_OBSERVATION_MAX_BUFFER_SIZE` | `10485760` |
| `TRAFFIC_OBSERVATION_MAX_FAILED_CALLS` | `100` |
| `TRAFFIC_OBSERVATION_MAX_KEYS` | `200` |
| `TRAFFIC_OBSERVATION_SAMPLES_PER_KEY` | `8` |
| `TRAFFIC_OBSERVATION_MIN_SAMPLES` | `3` |
| `AUTH_ENABLED` | `false` |
| `OIDC_ISSUER` | *(vide)* |
| `OIDC_CLIENT_ID` | *(vide)* |
| `OIDC_CLIENT_SECRET` | *(vide)* |
| `OIDC_REDIRECT_URI` | *(vide)* |
| `OIDC_SCOPES` | `openid profile` |
| `OIDC_USERNAME_CLAIM` | `preferred_username` |
| `OIDC_GROUPS_CLAIM` | `groups` |
| `OIDC_SIGN_IN_GROUPS` | *(vide)* |
| `OIDC_ADMIN_GROUPS` | *(vide)* |
| `OIDC_CA_FILE` | *(vide)* |
| `OIDC_FORMER_ISSUER` | *(vide)* |
| `KEYCLOAK_URL` | *(vide)* |
| `KEYCLOAK_REALM` | *(vide)* |
| `KEYCLOAK_CLIENT_ID` | *(vide)* |
| `KEYCLOAK_ISSUER` | *(URL du realm)* |
| `SUPER_ADMINS` | *(vide)* |
| `SHOW_RESET_BUTTON` | `false` |
| `KAFKA_ENABLED` | `false` |
| `KAFKA_BROKERS` | *(vide)* |
| `KAFKA_CONSUMER_GROUP` | `mimicway` |
| `KAFKA_LISTEN_TOPIC` | *(vide)* |
| `KAFKA_REPLY_TOPIC` | *(vide)* |
| `MESSAGE_LOG_TTL_MS` | `86400000` |
| `MESSAGE_LOG_MAX_BODY_SIZE` | `16384` |
| `TCP_MOCK_MAX_MESSAGE_SIZE` | `16384` |
<!-- settings:end -->

## Vérifier un téléchargement sans accès au réseau

Sur une machine qui a accès au réseau, avec [cosign](https://github.com/sigstore/cosign), récupérez la version et les clés publiques de Sigstore, puis transportez le dossier :

<!-- connected:start -->

```bash
base=https://github.com/Eoth/mimicway/releases/download/v0.6.0
for file in mimicway-0.6.0-x86_64-unknown-linux-musl.tar.gz SHA256SUMS SHA256SUMS.sigstore.json; do
  curl --fail --silent --show-error --location --remote-name "$base/$file"
done
cosign initialize
cp ~/.sigstore/root/tuf-repo-cdn.sigstore.dev/targets/trusted_root.json .
```

<!-- connected:end -->

Sur la machine isolée, dans ce dossier : la signature des sommes de contrôle, que seul le workflow de publication de ce dépôt peut produire, puis la somme de l'archive. Il n'y a rien à installer : l'archive contient un seul programme, qui se lance de là où il est.

<!-- isolated:start -->

```bash
cosign verify-blob SHA256SUMS --bundle SHA256SUMS.sigstore.json --trusted-root trusted_root.json \
  --certificate-identity https://github.com/Eoth/mimicway/.github/workflows/release.yml@refs/tags/v0.6.0 \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
sha256sum --ignore-missing --check SHA256SUMS
tar -xzf mimicway-0.6.0-x86_64-unknown-linux-musl.tar.gz --strip-components=1
```

<!-- isolated:end -->

## Ce que le binaire dit de lui-même

À partir de la version 0.6.0, sur n'importe quelle machine, sans accès au réseau. `report` ne démarre rien : la commande affiche la version, le commit, où cet environnement ferait écouter, écrire et se connecter Mimicway, et les limites en vigueur.

<!-- binary:start -->

```bash
./mimicway report
```

Les dépendances sont inscrites dans le binaire, au format de [cargo-auditable](https://github.com/rust-secure-code/cargo-auditable), que lisent les scanners de vulnérabilités. La liste n'oublie aucune crate, et en nomme quelques-unes qui ont été envisagées mais pas compilées. Sans scanner, sous Linux :

```bash
objcopy --dump-section .dep-v0=dependencies.z mimicway /dev/null
python3 -c 'import json, zlib
for crate in json.loads(zlib.decompress(open("dependencies.z", "rb").read()))["packages"]:
    print(crate["name"], crate["version"], crate.get("kind", "runtime"))'
```

<!-- binary:end -->

## Avis qui ne s'appliquent pas

Un avis listé ici est publié contre une dépendance, mais ne touche pas Mimicway. Quand il y en a un, chaque version porte la même liste dans un fichier OpenVEX (`mimicway-<version>.openvex.json`).

<!-- advisories:start -->
Aucun aujourd'hui.
<!-- advisories:end -->
