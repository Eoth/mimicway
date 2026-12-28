[English](../en/responses-and-templates.md)

# Réponses et templates

Quand une [règle](matching-rules.md) matche, Mimicway produit une réponse : un statut HTTP, des en-têtes et un corps (JSON, XML ou texte) qui peut être **statique** ou **dynamique** (avec des valeurs calculées à chaque requête).

## Choisir un format, puis un niveau de détail

Appuyez sur **Tab** pour atteindre le format sélectionné. Les flèches permettent de choisir entre JSON, XML, Texte, Modèle avancé, Flux d’événements, Fichier et Vide (204). Si le changement risque d’effacer votre saisie, **Annuler** est sélectionné par défaut. Appuyez sur **Entrée** pour garder votre brouillon ou sur **Tab** puis **Entrée** pour confirmer le changement.

Pour le JSON et le XML, commencez par coller un exemple et lancez son analyse. Choisissez **Modifier en détail** pour modifier la structure des mêmes champs. Vous pouvez replier la réponse sans perdre un exemple encore à analyser.

![Les six formats de réponse avec JSON sélectionné et les champs issus de l’exemple](screenshots/response-json-by-example.png)

### 1. Par l'exemple : coller une réponse existante

Pour les corps déjà complexes, il est souvent plus rapide de **coller une vraie réponse** (obtenue du vrai backend, par exemple) : Mimicway détecte chaque champ, et vous pouvez ensuite remplacer certaines valeurs par des variables ou des données factices, champ par champ. Chaque valeur peut aussi recevoir une **transformation** (voir « Transformations » plus bas), une valeur gardée comme une variable, exactement comme au niveau détaillé.

En JSON, les champs détectés sont listés **à plat**, avec une indentation pour les niveaux imbriqués : cela suffit pour les charges REST, généralement peu profondes. Un champ **objet** imbriqué affiche tout de même un **chevron** (▼/▶) à sa gauche pour le replier un moment (une note « (N masqués) » rappelle que du contenu est caché) : pratique quand un échantillon collé contient plusieurs objets imbriqués et que vous voulez vous concentrer sur l'un d'eux. Replier ne supprime jamais rien : seule la vue change, et tout est déplié par défaut.

En XML, souvent plus profondément imbriqué (une enveloppe SOAP, par exemple), ce niveau propose aussi :

- un **fil d'Ariane** (« → » entre dans un nœud, le chemin cliquable permet d'en ressortir),
- des **chevrons de pliage** (▼/▶), comme en JSON,
- la modification des **attributs XML** de chaque élément, racine comprise : un attribut détecté (comme une déclaration d'espace de noms `xmlns:soap="..."`) peut être remplacé par une variable ou conservé, comme un contenu texte.

![XML par l'exemple : fil d'Ariane après être entré dans un nœud, attributs affichés au-dessus](screenshots/response-xml-by-example-navigation.png)

Les préfixes d'espace de noms (`soap:Envelope`) et les déclarations `xmlns`/`xmlns:*` sont conservés tels quels, comme du texte ; Mimicway ne les résout pas. Coller du XML avec des espaces de noms fonctionne sans erreur, mais aucune validation sémantique n'est faite.

> Le niveau par l'exemple ne renomme, n'ajoute ni ne supprime un champ ou un nœud détecté : pour cela, cliquez sur **« Modifier en détail (structure complète) → »** (voir plus bas).

### 2. En détail : la structure complète

**« Modifier en détail (structure complète) → »**, sous la liste des champs, ouvre l'éditeur complet sur les *mêmes* champs : renommer une clé, ajouter, supprimer ou réordonner des champs, changer un type (valeur, objet, tableau), et construire une structure **entièrement nouvelle** quand vous ne partez d'aucun échantillon (le bouton est présent même quand rien n'a été collé : cliquez-le pour partir de zéro). Rien ne se perd en route : il révèle davantage de possibilités sur les données déjà là, il ne convertit ni ne recommence jamais.

**« ← Revenir à la vue « par exemple » »**, sous l'éditeur détaillé, fait le chemin inverse à tout moment, sans perte lui aussi (mêmes données, seule la vue change). Vous pouvez passer d'un niveau à l'autre autant de fois que vous le souhaitez avant d'enregistrer la règle.

Chaque champ **objet** ou **tableau** (JSON et XML) affiche un **chevron** (▼/▶) à sa gauche : cliquez-le pour **replier** le champ et masquer son contenu un moment, pratique quand une branche est configurée et que vous voulez vous concentrer sur le reste. Une note « (N masqués) » rappelle que du contenu est caché. Replier ne supprime jamais rien, et tout est déplié à l'ouverture du formulaire.

![Un champ JSON replié : le chevron pointe vers la droite et une note signale le contenu masqué](screenshots/rule-json-folded-node.png)

Pour circuler dans une structure profondément imbriquée, le bouton **→** d'un champ objet permet d'y entrer : l'éditeur n'affiche plus que ce niveau, sous un fil d'Ariane (un chemin cliquable comme `racine > customer > address`) qui permet d'en ressortir en un clic.

![Le constructeur JSON détaillé à l'intérieur de customer > address : le fil d'Ariane au-dessus des champs city et postcode](screenshots/response-json-breadcrumb.png)

### Changer de format en cours de route

Vous pouvez changer de format (de « Modèle avancé » à « XML », par exemple) après avoir commencé à écrire une réponse. Mimicway tente alors de **convertir** ce que vous avez déjà saisi au lieu de repartir de zéro :

- **Modèle avancé → JSON** ou **Modèle avancé → XML** : quand le texte est du JSON ou du XML valide (avec ses variables `{{...}}` déjà en place), il est repris tel quel dans la vue par l'exemple du nouveau format : champs, valeurs, pipes, et pour XML la balise racine et ses attributs.
- **JSON → Modèle avancé** ou **XML → Modèle avancé**, par l'exemple ou en détail : la réponse devient son template, variables et pipes compris, donc rien n'est perdu.
- Quand le contenu n'est **pas** valide dans le format cible, un avertissement explique pourquoi il ne peut pas être converti, et propose « Changer quand même » (partir à vide dans le nouveau format) ou d'annuler pour corriger le contenu d'abord.
- Certaines conversions restent volontairement manuelles (XML → JSON, par exemple) : l'avertissement le dit et suggère de passer par « Modèle avancé » comme étape intermédiaire.

### Rouvrir une règle restaure sa vue

Quand vous rouvrez une règle enregistrée, Mimicway se souvient de **la vue** qui l'a construite (par l'exemple ou en détail, JSON ou XML) et ouvre celle-là. Une règle construite par l'exemple se rouvre par l'exemple (avec « Modifier en détail » toujours à portée de main), une règle construite en détail se rouvre en détail. « Texte » et « Modèle avancé » sont restaurés aussi.

**Limite** : si la réponse a été modifiée hors de l'interface (fichier de configuration édité à la main, ancienne sauvegarde restaurée) et ne correspond plus à la forme qu'attend la vue retenue, Mimicway se rabat sur « Modèle avancé » au lieu d'afficher une erreur : votre contenu reste visible et modifiable, seule la vue structurée n'est pas restaurée. Un corps JSON collé par l'exemple sous forme de **tableau** se rouvre en tableau, dans sa vue ; en détail, les champs forment l'élément du tableau. Un tableau modifié à la main pour contenir plusieurs éléments se rabat sur « Modèle avancé », comme ci-dessus.

## Syntaxe des templates : `{{ }}`

Quel que soit l'éditeur utilisé, le résultat est un **template** : un texte JSON ou XML dans lequel les passages entre doubles accolades sont évalués à chaque requête.

| Écriture | Signification |
|---|---|
| `{` et `}` (accolade simple) | Caractères littéraux, comme dans n'importe quel JSON ou XML ; **pas** une variable |
| `{{variable}}` | Une expression évaluée à chaque requête |
| `{{variable \| transformation}}` | Une variable, puis transformée (voir « Transformations » plus bas) |

Exemple : `{"siret":"{{path.siret}}"}` renvoie le paramètre de chemin `siret` de la requête.

### Variables

| Variable | Contenu |
|---|---|
| `path.X` | Valeur du paramètre de chemin `X` (`{id}` dans l'URL du service, par exemple) |
| `query.X` | Valeur du paramètre de requête `X` (`?X=...`) |
| `header.X` | Valeur de l'en-tête HTTP `X` |
| `body.X` | Valeur au JSON Pointer `X` dans le corps de la requête (corps JSON seulement) |
| `xpath.X` | Valeur au XPath simplifié `X` dans le corps de la requête (corps XML ou SOAP seulement) |
| `fake.NomDuType` | Une donnée factice générée (voir plus bas) |
| `uuid` | Un identifiant unique généré |
| `now_ms` / `now_iso` / `now_epoch` | La date et l'heure actuelles, dans plusieurs formats |
| `seq` | Un compteur d'appels du service : 0 au premier appel, puis 1, 2… |
| `state` | L'[état](service-state.md) dans lequel le service répond : `start` tant qu'aucune règle n'en a changé |
| `self_url` | L'adresse de la requête, sans ses paramètres : `http://localhost:7342/orders/7`, pour un lien ou un en-tête `Location`. L'hôte est celui que le client a écrit ; `https` quand un proxy placé devant le dit (`X-Forwarded-Proto`). Vide au-delà de 2 000 caractères |
| `row.` | Une cellule de la ligne qu'une condition a trouvée dans une [table de données](data-tables.md) : `row.name` |
| `script` | Le résultat du [script Rhai](rhai-scripts.md) de la règle, si vous en avez écrit un |

Dans le constructeur (aux deux niveaux, en JSON comme en XML), le menu **source** de chaque champ en propose la plupart : « Paramètre d'URL {param} », « Paramètre de requête », « En-tête HTTP », « Résultat du script », etc. ; les autres s'écrivent dans une valeur fixe, par leur nom dans le tableau ci-dessus. Quelques-unes méritent un mot :

- **« Écho du corps (JSON Pointer) »** (`body.X`) n'extrait une valeur que si le corps de la requête est du **JSON**. Sur un corps XML ou SOAP, il ne donne jamais rien (le corps n'est tout simplement pas du JSON valide) : une valeur vide, pas une erreur.
- **« XPath (XML/SOAP) »** (`xpath.X`) est l'équivalent pour un corps **XML ou SOAP**, proposé dans le constructeur de réponse **XML** (aux deux niveaux). Le chemin suit la même syntaxe simplifiée qu'une [condition XPath](matching-rules.md#cas-dusage--une-même-url-une-réponse-différente-par-opération-soap) : des segments séparés par `/`, **sans préfixe d'espace de noms** (`Envelope/Body/recherche/Siret`, et non `SOAP-ENV:Body/ns3:recherche`). Il couvre « prendre cette valeur dans la requête et la remettre dans la réponse » sans [script Rhai](rhai-scripts.md#cas-dusage--recopier-une-valeur-de-la-requête-soap-dans-la-réponse).
- **« Résultat du script »** (`script.X`) : une fois cette source choisie, un champ **« Valeur »** apparaît (JSON et XML, aux deux niveaux) pour indiquer **quelle clé** du résultat du script utiliser. Laissez-le vide pour prendre `{{script}}` tel quel (le résultat entier, quand le script renvoie une simple chaîne), ou saisissez une clé (`name`, par exemple) pour obtenir `{{script.name}}` (quand le script renvoie un objet `#{ name: "...", ... }`). Sans lui, il n'y aurait aucun moyen de choisir une valeur parmi plusieurs valeurs renvoyées.

**Exemple vérifié** : un champ `siret` avec la source **« XPath (XML/SOAP) »**, la valeur `Envelope/Body/recherche/Siret` et la transformation `substr(0,9)` (pour garder les 9 premiers caractères) :

![Champ XML avec la source XPath (XML/SOAP), un chemin et un pipe substr](screenshots/response-xml-xpath-source.png)

Contre un `POST` dont le corps SOAP contient `<ns3:Siret>98765432109876</ns3:Siret>` sous `Envelope/Body/recherche` (même avec un `<Header></Header>` écrit en entier avant `<Body>`), la réponse contient `<siret>987654321</siret>`.

### Transformations (pipes)

Une variable peut être transformée avant d'être insérée : `lower`, `upper`, `trim`, `capitalize`, `first(N)` (les N premiers caractères), `last(N)`, `substr(debut,longueur)`, `default("valeur")` (valeur de secours si vide), `replace("a","b")`, `prepend("x")` (ajoute devant), `append("x")` (ajoute derrière), `length`, `fake(Type)` ([des données factices qui reviennent identiques](#des-données-factices-qui-reviennent-identiques)).

Exemple : `{{path.siret | first(9)}}` garde les 9 premiers caractères du SIRET reçu.

Une valeur de la requête écrite dans un document XML ou JSON s'échappe pour l'endroit où elle tombe, si bien que toute valeur garde le document bien formé : `xml_text` pour le texte d'un élément (`&`, `<`, `>`, un retour chariot en `&#13;`), `xml_attr` pour la valeur d'un attribut (guillemets compris, et tabulation, saut de ligne et retour chariot en références, qu'un lecteur changerait en espaces), `cdata` dans une section CDATA (`]]>` coupé en deux sections) ; dans les trois, un caractère que XML 1.0 interdit (caractères de contrôle sauf tabulation, saut de ligne et retour chariot, U+FFFE, U+FFFF) devient U+FFFD ; `json_string` dans une chaîne JSON (guillemets, barres obliques inverses et caractères de contrôle). Exemple : `<ref>{{xpath.Envelope/Body/GetStatus/ref | xml_text}}</ref>`. Les scripts ont les quatre mêmes fonctions. Hors de toute chaîne JSON, `json_value` écrit une valeur JSON : un texte qui est exactement un nombre JSON (`7`, `-0`, `1.0`, `1e5` ; pas `01`, `+1`, `.5` ni `1.`) ou exactement `true`, `false` ou `null` tel quel, tout autre texte en chaîne JSON, guillemets compris ; `{"id":{{path.id | json_value}}}` donne `{"id":7}` pour `/orders/7` et `{"id":"abc"}` pour `/orders/abc`, `{"active":{{query.active | json_value}}}` donne `{"active":true}` pour `?active=true`. Un script écrit une valeur JSON avec `to_json`, qui connaît son type.

Dans les constructeurs visuels, une aide accompagne chaque champ, sans avoir à connaître la syntaxe par cœur :

- le champ **transformation** d'une valeur liste chaque pipe avec ce qu'il fait, et montre son effet sur un exemple (`first(3)` : « abcdef » → « abc ») ; une valeur fixe accepte aussi un pipe, écrit pour vous sous la forme `{{"valeur" | pipe}}` ;
- une **valeur fixe** est un texte libre dans lequel `{{` liste les valeurs de la requête (`path.`, `query.`, `header.`, `fake.`…), puis `|` liste les pipes ;
- une ligne sous le champ signale ce que Mimicway ne lirait pas comme voulu : une transformation inconnue (la valeur sortirait inchangée), un argument numérique laissé à `N`, une valeur inconnue (remplacée par un texte vide) ou un `{{` que rien ne ferme.

### Dates dans une autre unité ou un autre format

Un champ qui attend une date en millisecondes, en secondes ou en minutes depuis 1970 (un horodatage Unix), ou dans un format donné, la prend d'une date ISO 8601, sans conversion à la main :

| Expression | Résultat |
|---|---|
| `{{"2026-12-31T10:00:00Z" \| epoch_ms}}` | `1798711200000` |
| `{{"2026-12-31T10:00:00Z" \| epoch_seconds}}` | `1798711200` |
| `{{"2026-12-31T10:00:00Z" \| epoch_minutes}}` | `29978520` |
| `{{"2026-12-31T10:00:00Z" \| date("yyyy-MM-dd")}}` | `2026-12-31` |
| `{{now_iso \| epoch_minutes}}` | L'heure actuelle, en minutes |
| `{{body.created \| date("dd/MM/yyyy")}}` | La date `created` d'une requête JSON, en jour/mois/année |

- La date est un texte entre guillemets doubles écrit dans le template, ou toute variable qui en contient une (`now_iso`, `body.*`, `query.*`, `script.*`…).
- Formes acceptées : `2026-12-31`, `2026-12-31T10:00`, `2026-12-31T10:00:00`, avec une fraction (`.250`) et un décalage (`Z`, `+02:00`, `-0500`) ; une espace peut remplacer le `T`. Sans décalage, la date est en UTC, comme `now_iso`.
- `date("…")` remplace `yyyy`, `MM`, `dd`, `HH`, `mm`, `ss` et `SSS` (millisecondes) et garde le reste : `date("dd/MM/yyyy HH:mm")` donne `31/12/2026 10:00`.
- Une valeur qui n'est pas une telle date (`31/12/2026`, un nombre) ressort telle quelle : l'erreur se voit dans la réponse au lieu d'un nombre faux.
- Dans le constructeur visuel, choisissez le pipe dans le champ transformation de la valeur, quelle que soit sa source, ou écrivez l'expression entière dans une valeur fixe.

### Données factices (`fake.*`)

La [langue des données fictives du service](services.md) s'applique à `FirstName`, `LastName`, `StreetName`, `City`, `Postcode`, `PhoneNumber`, `FullAddress` et `Iban`. Par exemple, `{{fake.FullAddress}}` peut donner `42 Maple Avenue, Boston MA 02108` en `en-US` ou `Gartenweg 42, 10115 Berlin` en `de-DE`. Utilisez `FullAddress` pour associer la ville à son code postal. Deux expressions séparées tirent leurs valeurs indépendamment, sauf si elles partagent une [graine](#des-données-factices-qui-reviennent-identiques). Le même choix vaut pour les en-têtes de réponse, les événements, les réponses Kafka et la fonction de script `fake("City")`.

`PhoneNumber` utilise le format national et les plages réservées à la fiction en France, aux États-Unis, au Royaume-Uni et en Allemagne. Les préfixes espagnol et italien sont hors des attributions actuelles, qui peuvent changer. N'appelez jamais les numéros générés. `Iban` calcule la clé internationale et, selon le pays, les clés nationales françaises, espagnoles ou italiennes. Les États-Unis n'utilisent pas l'IBAN, donc `en-US` renvoie un IBAN français. Ces exemples ne correspondent à aucun compte vérifié.

`PhoneNumberFR`, `CityFR`, `PostcodeFR`, `FullAddressFR`, `CountryFR`, `IbanFR`, `Siren` et `Siret` conservent leur comportement français d'origine dans tous les cas. En particulier, `PhoneNumberFR` tire toujours des numéros mobiles ordinaires. Vous pouvez aussi choisir un e-mail, une entreprise, une date passée ou future, un horodatage, un booléen, du texte de remplissage ou, dans le constructeur, un entier dans une plage (`Integer{min,max}`).

Dans le constructeur, choisissez **Donnée fictive** comme source d'un champ, puis le type de donnée dans le menu voisin. L'expression écrite pour le champ (`{{fake.CompanyName}}`) s'affiche à sa droite, et une nouvelle valeur est tirée à chaque requête.

![Deux champs d'un exemple JSON collé passés en données factices : un nom d'entreprise et une ville française](screenshots/response-fake-data.png)

### Des données factices qui reviennent identiques

Une donnée factice est retirée au hasard à chaque réponse : deux réponses sur le client 42 nommeraient deux personnes. La transformation `fake(Type)` prend au contraire une valeur comme graine, et la même graine donne toujours la même donnée factice : dans une liste et dans son détail, dans tous les services qui ont la même langue des données fictives, après un redémarrage et sur une autre machine.

| Expression | Résultat, en `fr-FR` |
|---|---|
| `{{path.id \| fake(LastName)}}` | Pour `/customers/42` : `Lefebvre`, à chaque appel |
| `{{"42" \| fake(LastName)}}` | `Lefebvre` aussi : une liste écrite à la main s'accorde avec le détail |
| `{{"42" \| fake(City)}}`, `{{"42" \| fake(Postcode)}}` | `Strasbourg`, `67000` : avec une même graine, une ville et son code postal vont ensemble, et un `Siret` commence par son `Siren` |

- Les types sont ceux de `fake.*`. Un type inconnu donne un texte vide.
- Une date ou un horodatage avec une graine ne bouge pas avec le jour : `DatePast` et `TimestampMs` tombent entre 2020 et 2024, `DateFuture` entre 2050 et 2054.
- Deux graines peuvent donner la même valeur : les listes de noms et de villes sont courtes. N'utilisez pas une donnée factice comme identifiant.
- Dans le constructeur par fragments, un fragment **Donnée fictive** a un champ de graine, un texte pris tel quel (pour une valeur de la requête, écrivez un fragment de template) ; laissé vide, une nouvelle valeur est tirée à chaque requête. Dans un script, écrivez `fake("LastName", request.path.id)`.

## Templates dans les en-têtes de réponse

Une valeur d'en-tête peut aussi contenir des expressions, avec les variables et les transformations d'un corps. Par exemple, une file d'attente qui répond `201` avec l'adresse du nouvel élément :

| En-tête | Valeur |
|---|---|
| `Location` | `http://{{header.host}}/jenkins/queue/item/{{path.job}}-{{seq}}/` |

Contre `POST /jenkins/job/billing/build` envoyé à `localhost:7342`, le premier appel reçoit `http://localhost:7342/jenkins/queue/item/billing-0/`, le suivant `…/billing-1/` : `{{header.host}}` est l'adresse que le client a appelée, donc le lien marche quels que soient le port ou la machine, et `{{seq}}` compte les appels du service.

- Une valeur sans `{{` part telle qu'elle est écrite, comme avant.
- Les noms d'en-tête ne sont jamais des templates.
- Une valeur dont le résultat ne peut pas être un en-tête (un retour à la ligne pris dans le corps de la requête, par exemple) est retirée de la réponse, qui part quand même ; le journal du serveur dit quel en-tête.
- Le [testeur de règle](rule-tester-and-conflicts.md#voir-les-en-têtes-de-réponse-tels-quils-partiront) montre chaque en-tête tel qu'il partirait pour une requête capturée.

## Mode chaos : pannes et lenteurs à la demande

Pour tester comment une application se comporte face à un backend peu fiable, chaque réponse simulée peut activer un « mode Chaos » :

- **Latence** : un délai fixe, ou aléatoire entre un minimum et un maximum, avant de répondre.
- **Taux d'erreur** : une part des requêtes reçoit une erreur HTTP au lieu de la réponse normale (statut configurable, `500` par défaut), ou une panne de réseau (voir plus bas).
- **Débit du corps** : la réponse part à tant d'octets par seconde, pour voir avancer une barre de progression ou un client renoncer. Un corps prend dix minutes au plus : un plus long part plus vite que demandé.
- **Appels au plus** : au-delà de tant d'appels dans un temps donné, la règle répond `429` avec un en-tête `Retry-After`, comme une API à quota. Le temps commence au premier appel. Tous les clients de la règle comptent, et un scénario a son propre compte.

Ces réglages apparaissent quand l'interrupteur **Mode chaos** de la règle est activé. Quand une latence minimale et une latence maximale sont toutes deux renseignées, chaque délai est tiré entre les deux et la latence fixe est ignorée.

![Mode chaos activé : une latence entre 200 et 800 ms, et 20 % des requêtes reçoivent une erreur 503](screenshots/rule-chaos-settings.png)

### Pannes de réseau

Un vrai backend n'échoue pas toujours par un `500` bien propre. **Nature de l'erreur** termine la part des requêtes ci-dessus par une connexion fermée :

| Choix | Ce que reçoit le client |
|---|---|
| Connexion fermée sans réponse | Rien : `curl` dit `Empty reply from server`. |
| Connexion fermée après les en-têtes | Le statut et les en-têtes, puis une erreur de transport. |
| Connexion fermée au milieu du corps | La moitié du corps, sous la longueur du tout : `curl` dit combien d'octets manquent. |

Mettez le taux d'erreur à 1 pour que chaque requête échoue ; choisir une panne le fait quand le taux est à 0. Dans un navigateur, `fetch` échoue comme quand le réseau est perdu. Le [journal des requêtes](request-log.md) dit où la connexion a été fermée. Une réponse sans corps, ou dont le client ne pourrait pas distinguer une coupure de la fin (un `HEAD`, un `204`, un `Content-Length` écrit plus court que le corps), est fermée sans réponse à la place, quel que soit le choix : l'appel échoue quand même.

Dans un fichier de configuration, ou par l'API, le `chaos` de la réponse contient ces réglages :

```json
"chaos": {
  "error_rate": 0.2,
  "fault": "MidBody",
  "bytes_per_second": 2000,
  "limit": { "calls": 10, "seconds": 60 }
}
```

`fault` vaut `NoResponse`, `AfterHeaders` ou `MidBody` ; sans lui, une erreur est une réponse de statut `error_status`. Un [scénario](scenarios.md) a son propre mode chaos, réglé de la même façon.

- Les comptes sont gardés en mémoire : ils repartent quand Mimicway redémarre, quand la limite change, ou quand la règle est renommée.
- Une réponse lente occupe une des places de `MAX_OPEN_STREAMS`, et une de plus par 256 Kio ; sans place libre, l'appel reçoit `503`.
- Un appel qui reçoit un `429` n'est pas une réponse de la règle : il ne compte pas pour l'[état](service-state.md) du service.
- Derrière un reverse proxy, le client voit ce que le proxy fait d'une connexion fermée, souvent un `502`.

## Server-sent events : une réponse envoyée événement par événement

Un client qui suit un journal ou une progression, comme une chaîne de déploiement, le lit en server-sent events (`text/event-stream`) : des lignes poussées une à une, souvent une marque de fin, et parfois un flux coupé en plein milieu. Le format **Flux d'événements** répond ainsi : au lieu d'un corps, la règle contient une liste d'événements.

![Le formulaire de règle avec trois événements : un délai et des données pour chacun, et un nom pour le dernier](screenshots/rule-event-stream.png)

- **Données** : un template, comme un corps, avec les mêmes variables et transformations ; chacune de leurs lignes devient une ligne `data:`.
- **Nom de l'événement** (facultatif) : envoyé en `event:` avant les données. Une marque de fin est un événement comme un autre, en dernier dans la liste (`endofstream`, par exemple).
- **Délai** : les millisecondes à attendre avant l'événement, comptées depuis le précédent, ou depuis les en-têtes de la réponse pour le premier.
- **Fin du flux** : après le dernier événement, la réponse se termine. **Coupure à la place de l'événement N** envoie les événements avant N, attend le délai de N, puis ferme la connexion sans terminer la réponse : le client reçoit une erreur de transport, comme quand son serveur disparaît, ce qui teste sa façon de reprendre.

Avec les événements de l'image, `GET /log/42` reçoit aussitôt `data: pulling image`, 400 ms plus tard `data: run 42` et `data: copied 3, failed: 0` (deux lignes d'un même événement), puis `event: endofstream` et ses données, et la réponse se termine.

Dans un fichier de configuration ou par l'API, les événements sont dans les `events` de la réponse ; `cut_at`, compté depuis 0 et absent pour un flux qui se termine, est l'événement que la coupure remplace (ici le deuxième, donc le client reçoit `pulling image`, puis une erreur de transport) :

```json
"response": {
  "status": 200,
  "headers": [],
  "body": [],
  "events": {
    "events": [
      { "data": "pulling image" },
      { "data": "run {{path.run}}\ncopied 3, failed: 0", "delay_ms": 400 },
      { "event": "endofstream", "data": "endofstream" }
    ],
    "cut_at": 1
  }
}
```

- `Content-Type: text/event-stream` et `Cache-Control: no-cache` sont ajoutés si la règle ne les fixe pas ; le statut et les autres en-têtes sont ceux de la règle, [templates](#templates-dans-les-en-têtes-de-réponse) compris.
- Les données de chaque événement sont rendues à l'arrivée de la requête : `{{now_iso}}` donne l'heure de la requête, pas celle de l'événement.
- Le mode Chaos s'applique avant le premier événement : sa latence retarde tout le flux, et une erreur injectée répond à sa place. Une panne de réseau ferme la connexion avant le premier événement, ou après la moitié d'entre eux. Le débit du corps ne s'applique pas.
- Le [journal des requêtes](request-log.md#une-réponse-envoyée-en-server-sent-events) note le flux une fois, et montre les événements qu'il a envoyés et comment il s'est terminé.

## Une réponse qui est un fichier : PDF, image, archive

Un template ne peut pas contenir un PDF, une image ou une archive. Le format **Fichier** répond avec un fichier que vous choisissez, octet pour octet. Choisissez-le dans le formulaire : il est envoyé aussitôt à Mimicway, et son type de contenu va dans les en-têtes de la réponse, où vous pouvez le changer. Le statut, les autres en-têtes, le script et le [mode chaos](#mode-chaos--pannes-et-lenteurs-à-la-demande) de la règle s'appliquent comme à toute réponse : un fichier peut être envoyé lentement, ou coupé à la moitié.

Mimicway garde les fichiers dans le répertoire `files/` de son répertoire de données, chacun sous le SHA-256 de ses octets, et la règle désigne le fichier par lui :

```json
"response": {
  "status": 200,
  "headers": [{ "name": "Content-Type", "value": "application/pdf" }],
  "body": [],
  "file": { "sha256": "0b0f…64 chiffres", "name": "facture.pdf" }
}
```

- Par l'API, envoyez d'abord les octets : `curl --data-binary @facture.pdf http://localhost:7342/api/files` répond `{"sha256": "…"}`. `GET /api/files/{sha256}` rend le fichier.
- **Exporter** met les fichiers des règles dans le fichier téléchargé, et **Importer** les apporte avec les services. Une configuration copiée à la main (`mock-config.yaml`) a besoin du répertoire `files/` à côté d'elle.
- Une règle dont le fichier n'est pas sur le serveur répond `500` et nomme le fichier ; son formulaire le dit aussi.

## Prérequis et limites

- Aucun prérequis : disponible dans toutes les installations.
- Le niveau par l'exemple ne renomme, n'ajoute ni ne supprime de champ : cliquez sur « Modifier en détail » pour cela, sans perdre ce que vous avez saisi.
- En XML, un espace de noms (`xmlns:...`) est conservé tel quel dans la balise ou l'attribut, sans résolution (voir « Par l'exemple » plus haut).
- En XML toujours, un nœud qui mêle texte direct et éléments enfants (« contenu mixte ») n'est pas représenté fidèlement : les éléments enfants sont conservés, le texte direct est abandonné.
- Un flux d'événements contient au plus 1 000 événements, chacun attend au plus 60 secondes et tous au plus 10 minutes ; ces bornes sont vérifiées à l'enregistrement de la règle. Ses événements rendus tiennent au plus 1 Mio, sinon la requête reçoit un 500. Au plus `MAX_OPEN_STREAMS` flux sont ouverts en même temps (256 par défaut) ; le suivant reçoit un 503.
- Un fichier fait au plus 10 Mio, et ceux de toutes les règles 20 Mio (`MAX_FILES_BYTES`). Quand la place manque, Mimicway retire les fichiers que ni une règle ni une sauvegarde ne nomme plus, une heure après leur envoi. Une réponse au statut 204 ou 304 n'a pas de fichier.
- Un message Kafka ne reçoit jamais la réponse d'une règle qui envoie des événements ou un fichier : une telle règle n'a pas de texte à renvoyer, et la règle suivante qui correspond répond à sa place.
- Un corps JSON dont la racine est un tableau (possible seulement par l'exemple) ne peut pas être restauré dans une vue structurée à la réouverture de la règle (voir « Rouvrir une règle restaure sa vue » plus haut).
