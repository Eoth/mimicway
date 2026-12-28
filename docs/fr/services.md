[English](../en/services.md)

# Services et routage

Un **service** est l'unité de base de Mimicway : il représente une API que vous voulez simuler ou relayer. Chaque service créé est aussitôt joignable sur sa propre URL, sans rien redémarrer.

## Créer un service

Sur l'écran d'accueil, **« + Ajouter un service »** ouvre un formulaire avec :

- **Nom** : identifie le service et forme le premier segment de son URL (voir plus bas). Lettres, chiffres, tirets et tirets bas uniquement.
- **Chemin d'écoute** (`listen_path`) : la partie de l'URL après le nom du service, par exemple `/v1/users/{id}`. Il peut contenir des paramètres entre accolades (`{id}`) que les réponses peuvent reprendre. Laissé vide, le service répond à **n'importe quel chemin** sous son nom.
- **Service purement mocké** (interrupteur) : voir la section suivante.
- **URL cible réelle** (`real_target_url`) : l'adresse du vrai backend, utilisée quand une requête est relayée en mode proxy (voir plus bas) et par le [test de disponibilité](availability-check.md). C'est une adresse absolue qui nomme son hôte (`http://hote:port/chemin`) : `localhost:8080`, `http:` ou `http:///x` sont refusés, car le chemin de chaque requête est ajouté à la cible et, sans hôte, choisirait où va la requête. Une cible enregistrée avant cette règle qui ne nomme aucun hôte (`http:`, `http:/`) n'est plus relayée (502) tant qu'elle n'est pas corrigée ; des espaces autour d'une cible sont refusés aussi. Le relais ne parle que HTTP et HTTPS : une cible dans un autre schéma (`ftp://`, `ws://`, `file://`) est refusée, et une cible enregistrée avant n'est pas relayée (502, la réponse nomme le schéma).
- **Type de service** : REST (par défaut) ou SOAP ; voir la section plus bas.
- **Heure des réponses** (`clock`) [fige ou décale l'heure](frozen-time.md) que donnent les réponses.
- **Langue des données fictives** (`fake_data_locale`) détermine les [noms, adresses, téléphones et IBAN](responses-and-templates.md) que le service génère. Choisissez la France (`fr-FR`), les États-Unis (`en-US`), le Royaume-Uni (`en-GB`), l'Allemagne (`de-DE`), l'Espagne (`es-ES`) ou l'Italie (`it-IT`). À la création, le formulaire en français propose la France. En anglais, il propose les États-Unis ou le Royaume-Uni si le navigateur indique `en-GB`. En modification, il garde le choix enregistré. **Par défaut (France)** omet la clé du YAML et conserve le comportement des services existants.
- **Groupe** (optionnel, proposé dès qu'un groupe existe) : rattache le service à un [groupe](groups.md).

Un nouveau service avec une cible démarre en mode proxy : il relaie chaque requête jusqu'à ce que vous activiez l'interrupteur **Mock** de sa carte dans la liste des services (voir plus bas).

![Formulaire de création d'un service](screenshots/service-create-form.png)

## Service purement mocké (aucune cible)

Certains services n'ont jamais vocation à relayer une vraie requête : ils ne produisent que des réponses simulées, et leur saisir une URL cible n'a aucun intérêt. L'interrupteur **« Service purement mocké »** supprime cette étape :

- Une fois activé, le champ **URL cible réelle** disparaît du formulaire, de même que le [test de disponibilité](availability-check.md), qui n'a pas de sens sans cible.
- Le service reste en mode mock (l'interrupteur ne peut pas être désactivé pour un service sans cible : relayer vers nulle part ne pourrait qu'échouer).
- Le désactiver à tout moment, y compris en modification, réaffiche le champ cible sans rien perdre : règles, groupe et type de service restent tels quels.

![Le formulaire avec « Service purement mocké » activé : le champ cible a disparu](screenshots/service-purely-mocked-form.png)

**Une requête qu'aucune règle ne matche** : sur un service purement mocké, la réponse est un `404` avec un message explicite (`No rule matches this request: this service is purely mocked (no target configured).`) plutôt qu'une tentative ratée de relais vers une adresse vide.

**Une règle en action « Proxy » n'a pas de sens sur un service purement mocké** : le formulaire de règle ne propose donc que « Mock » pour ces services.

**Rendre purement mocké un service existant dont certaines règles utilisent « Proxy »** : Mimicway avertit au lieu de bloquer. Le message liste les règles concernées (elles cesseront de relayer et répondront par une erreur claire) et propose « Enregistrer quand même » ou de revenir en arrière pour les corriger d'abord.

## Comment l'URL est construite

Chaque service vit dans son propre espace de noms, si bien que les services n'entrent jamais en collision :

```
/{nom-du-service}/{chemin-d-ecoute}
```

ou, quand le service appartient à un groupe :

```
/{code-du-groupe}/{nom-du-service}/{chemin-d-ecoute}
```

| Nom du service | Chemin d'écoute | URL à appeler |
|---|---|---|
| `insee` | `/v4/sirene/{siret}` | `GET /insee/v4/sirene/44306184100047` |
| `accounts` | `/login` | `POST /accounts/login` |
| `users` | *(vide)* | `GET /users/n-importe-quoi` (n'importe quel chemin) |

L'URL exacte à appeler est toujours affichée sur la page du service : inutile de la reconstituer à la main.

![La page d'un service avec son URL de test](screenshots/service-detail-url.png)

## Mock ou proxy : deux modes, deux niveaux

Mimicway peut soit **répondre lui-même** à une requête (mode *mock*, avec la réponse que vous avez configurée), soit **la transmettre au vrai backend** et renvoyer sa réponse telle quelle (mode *proxy*). Ce choix existe à deux niveaux :

- **Au niveau du service** : l'interrupteur de mock fait de TOUT le service un proxy pur (aucune règle n'est évaluée, chaque requête part directement vers `real_target_url`) ou le met en mode mock (les règles du service sont évaluées, voir [Règles de correspondance](matching-rules.md)).
- **Au niveau de la règle** : quand le service est en mode mock, chaque règle peut elle-même être réglée sur « mock » (répondre avec le contenu configuré) ou « proxy » (relayer au vrai backend les requêtes qu'elle matche). On obtient ainsi un **mock partiel** : par exemple, simuler seulement les cas d'erreur et laisser tout le reste atteindre le vrai service.

Dans les deux cas, une requête relayée garde sa méthode, ses paramètres, ses en-têtes et son corps : rien n'est modifié ni perdu en route. Mimicway ajoute seulement, après les valeurs de l'appelant, `X-Forwarded-Host` (l'adresse qu'a utilisée l'appelant), `X-Forwarded-Proto` et une marque `Mimicway-Hop`. Le nom de l'en-tête dit au backend que la requête est passée par Mimicway ; sa valeur ne nomme rien : seize chiffres hexadécimaux qui ne nomment ni l'instance, ni le service, ni la cible, ni l'appelant, et diffèrent d'un Mimicway à l'autre.

Cette marque permet à un service de reconnaître une requête qui lui revient. Une cible qui ramène au même service sous une autre adresse de son Mimicway (l'adresse de son conteneur, le nom de service d'un cluster) relaierait sinon le même appel vers lui-même jusqu'à saturer ses en-têtes : dès le premier retour, Mimicway répond `508 Loop Detected` avec une phrase qui le dit, que l'appelant reçoit par le premier relais. Une chaîne de services, d'un Mimicway ou de plusieurs, relaie comme avant, même à travers un backend qui transmet tous les en-têtes qu'il reçoit. Une boucle entre services est refusée quand une requête revient à l'un d'eux avec le chemin qu'il a envoyé, ou avec un chemin qu'il enverrait de nouveau. Une boucle dont le chemin s'allonge à chaque passage ne montre jamais deux fois le même chemin à un service, entre les services d'un même Mimicway comme entre ses réplicas : une requête déjà passée par 16 relais, de ce Mimicway ou d'autres, est refusée par un `508` qui le dit. Une chaîne de plus de 16 services l'est aussi. Quand l'appelant envoie déjà une cinquantaine d'en-têtes, ou que les cibles ajoutent des chemins très longs, la boucle s'arrête plus tôt, par un `431` ou un `502`. Non reconnue : une boucle qui passe par un intermédiaire qui retire la marque de ce qu'il transmet ; `PROXY_ALLOWED_TARGETS` ou une règle de sortie réseau l'arrête toujours.

## Type de service : REST ou SOAP

Le sélecteur « Type de service » fixe le traitement des requêtes techniques SOAP (WSDL, le fichier qui décrit une API SOAP) :

- **REST** (par défaut) : comportement standard, sans traitement propre à SOAP.
- **SOAP** : les requêtes WSDL peuvent soit être **relayées telles quelles au vrai backend** (`Proxy`/`Auto`, pratique pour laisser un client SOAP découvrir le vrai contrat d'API), soit **recevoir la réponse de vos règles simulées** (`Mock`, pour simuler aussi la description du service).

![Le formulaire de service avec « SOAP / XML » sélectionné](screenshots/service-form-soap.png)

Passer un service en SOAP se fait entièrement dans ce formulaire : rien d'autre à configurer.

## Modifier, dupliquer, supprimer

- **Modifier** ouvre le même formulaire, prérempli.
- **Dupliquer** préremplit un nouveau formulaire à partir d'un service existant (nom suggéré `{nom}-copie`, modifiable) : un moyen rapide de créer une variante.
- **Supprimer** retire ce service seulement : un service du même nom dans un autre groupe n'est pas touché (deux services peuvent porter le même nom s'ils sont dans des groupes différents, ou si l'un n'a pas de groupe et l'autre en a un).

## Retrouver un service

La liste des services a un champ de recherche qui filtre par nom, chemin, URL ou groupe, et ouvre le groupe d'un résultat qui se trouve dans un groupe replié.

À côté de la recherche, **Vue compacte** montre chaque service sur une ligne : son nom, s'il est simulé, son interrupteur **Mock** et **Configurer**, de sorte qu'un groupe de quinze services tient dans un écran. Le nom est un bouton qui déplie la fiche complète du service (URL de test, cible, disponibilité, règles, duplication) et la replie, à la souris ou au clavier. Un service replié ne demande rien à sa cible : sa disponibilité se vérifie, comme dans la vue détaillée, par le bouton de sa fiche dépliée. La recherche lit ce qu'une ligne repliée ne montre pas (chemin, cible), et un service déplié le reste au retour de sa page. Le choix de la vue est gardé par le navigateur, comme le thème ; les services dépliés sont oubliés quand la page est rechargée.

## Prérequis et limites

- Aucun prérequis : disponible dans toutes les installations.
- Un nom de service doit être unique **dans son périmètre** (sans groupe, ou dans un groupe). Deux services du même nom dans deux groupes sont autorisés et distingués partout dans l'interface.
- Certains noms sont réservés par Mimicway lui-même (`api`, `auth`, `assets`, `index.html`, `favicon.ico`, `runtime-config.json`) et ne peuvent pas nommer un service, pour qu'ils ne masquent jamais l'interface.
- Mimicway réserve aussi tous les noms de service qui commencent par `api`, en majuscules ou en minuscules. Si le formulaire refuse `Api-commandes`, choisissez `commandes`. Vous pouvez garder `/api/config` comme chemin d'écoute pour répondre sur `/commandes/api/config`.
