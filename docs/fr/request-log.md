[English](../en/request-log.md)

# Journal des requêtes

**« Logs »** dans la barre de navigation ouvre l'historique des dernières requêtes reçues par Mimicway, tous services confondus. Il montre ce que l'application testée a réellement envoyé, et aide à diagnostiquer une règle qui ne se déclenche pas comme prévu.

![Le journal des requêtes avec les derniers appels reçus par un service](screenshots/request-log-list.png)

## Ce que montre une entrée

- La date et l'heure de la requête, sa méthode et son chemin.
- Le service, et le mode dans lequel elle a été traitée : simulée, relayée, ou sans règle correspondante.
- La règle qui a répondu, s'il y en a une, et le statut renvoyé.
- Une requête qui n'a eu de réponse ni d'une règle ni d'une cible y est aussi : `refused` quand Mimicway a répondu avant de lire ses règles (un corps de plus de 10 Mio), `abandoned`, sans statut, quand le client est parti avant.
- Un [rappel](callbacks.md) fait par une règle a sa propre ligne : l'adresse appelée, le statut de sa réponse, et dans les détails le corps envoyé, ou pourquoi rien n'a répondu.

Chaque entrée tient sur une ligne, qui passe à la ligne sur un écran étroit, jusqu'à un téléphone tenu droit : un chemin ou une cible trop longs sont coupés sur leur ligne et montrés en entier dans le détail, et le bouton de détail reste visible.

Le bouton de détail ouvre ces mêmes informations pour une entrée. En coulisse, Mimicway conserve aussi la requête elle-même (en-têtes, paramètres de requête et de chemin, corps) quand elle est disponible (voir « Limites » plus bas) : c'est cette capture que le [testeur de règle](rule-tester-and-conflicts.md) rejoue contre un brouillon de règle.

![Détail d'une entrée du journal : méthode, chemin, mode et règle correspondante](screenshots/request-log-detail.png)

## Les appels d'une action, dessinés

Un clic dans l'application testée appelle souvent plusieurs services de suite. **« Dessiner les appels »** les met dans l'ordre : une ligne verticale pour l'application et une par service appelé, une flèche par appel avec sa requête, son statut et le temps que la réponse a pris. Un appel auquel un mock a répondu est dessiné en tirets, un appel relayé à un vrai service en trait plein, et celui qui n'a eu ni l'un ni l'autre en rouge. Le tableau sous le dessin dit la même chose.

- **Ce qui fait une action.** Les appels qui portent le même identifiant de trace font une action, où qu'ils soient dans le journal : une application instrumentée avec OpenTelemetry l'envoie dans l'en-tête `traceparent`, aux services mockés comme à ceux relayés. Les autres font une action tant qu'ils se suivent de près ; choisissez après combien de temps sans appel une nouvelle commence.
- Un [rappel](callbacks.md) n'a pas de trace : il se trouve parmi les appels qui se sont suivis à ce moment-là.
- Le dessin suit les filtres du journal, un service ou une période par exemple.
- **« Enregistrer le dessin »** donne un fichier SVG, **« Enregistrer en texte »** une ligne par appel, pour un ticket ou un document. Les deux contiennent les adresses appelées, telles que le journal les montre.

Le temps d'un appel relayé est celui que le vrai service a mis à commencer sa réponse.

## Pourquoi cette réponse

Dans le détail d'une entrée, **« Pourquoi cette réponse »** le dit avec des mots : la règle qui a répondu, sous forme de phrase, et ce que chacune de ses conditions a trouvé dans la requête. Quand aucune règle n'a répondu, il nomme **la plus proche** et montre ce qui l'a empêchée de répondre, avec la valeur que portait la requête : un paramètre `plan` à `free` là où la règle demande `vip`, par exemple.

![Pourquoi aucune règle n'a répondu : la règle la plus proche et la condition en échec](screenshots/request-log-why.png)

Le verdict est calculé quand vous le demandez, avec la requête gardée par le journal et les règles telles qu'elles sont maintenant : si une règle a été modifiée, renommée ou supprimée depuis, c'est dit. Le journal ne garde pas tout : une condition sur la valeur d'un en-tête, quand cette valeur est un identifiant, ou sur un corps tronqué dans le journal, est donnée comme invérifiable plutôt que devinée.

**« Copier un rapport »** copie un texte à coller dans un ticket : la requête, le verdict de chaque condition, la règle et la version de Mimicway. Rien n'est envoyé. Les identifiants des en-têtes n'y sont pas, ni ceux de la requête ni ceux que contient la règle ; un identifiant dans une adresse ou un corps y est, comme dans le journal : relisez le texte avant de le coller. Une autre instance [le rejoue](rule-tester-and-conflicts.md#rejouer-un-rapport-de-problème), sans le service ni la requête.

## D'une requête sans règle à une règle

Une requête qu'aucune règle n'a prise est marquée « no-rule », et sa ligne a un bouton **« Créer une règle »** : le formulaire de règle s'ouvre sur le service, rempli avec la méthode et le chemin de la requête, `/` quand elle demandait la racine du service. Enregistrez-la telle quelle et la requête suivante reçoit un 200 ; la réponse, et les conditions si elle ne doit pas répondre à toutes les requêtes sur ce chemin, s'écrivent dans le formulaire comme pour toute règle.

La page d'un service dit **combien de requêtes chacune de ses règles a prises**, pour qu'une règle qui ne répond jamais se voie, et combien n'ont trouvé aucune règle, avec un bouton qui ouvre le journal sur elles. Les compteurs vont au-delà des 200 entrées du journal. Ils partent du démarrage de Mimicway, ou du remplacement de toute la configuration (import, sauvegarde restaurée, réinitialisation) ; une règle qui change de nom, ou dont le service change de nom ou de groupe, repart de zéro. **« Vider le journal »** les remet tous à zéro avec les entrées, pour tous les services auxquels vous avez accès et tous ceux qui les utilisent, quels que soient les filtres : videz-le, rejouez les tests de l'application, et les règles restées à « Aucune requête » sont celles dont les tests n'ont pas besoin.

## Les règles sont-elles encore justes ?

Un mock ne dit rien quand la vraie API change. Sur la page d'un service mocké qui a une cible, **« Comparer avec le vrai service »** renvoie les dernières requêtes auxquelles ses règles ont répondu, cette fois au vrai service, et compare les deux réponses de chacune : le statut, le type de contenu, et en JSON ou en XML les champs et le type de leurs valeurs. Un champ renommé dans le vrai service apparaît comme un champ que seul le vrai service a, et un que seul le mock a, sous le nom de sa règle.

- **Aucune valeur n'est affichée** : `customer.vat`, jamais ce qu'il contient. Deux réponses diffèrent par leurs dates et leurs identifiants sans que le mock ait tort, et les vraies parlent de vraies personnes. Les noms des champs sont affichés. Celui qui est lui-même une valeur (une adresse e-mail, un numéro, une date), ou qui y ressemble, se lit `{*}`, et plus de vingt qu'un seul côté possède font une ligne ; mais rien ne distingue un nom d'utilisateur écrit à la place d'un champ du nom d'un champ.
- **Rien n'est modifié au passage** : seules les requêtes `GET` et `HEAD` partent. Le panneau liste les autres méthodes que contient le journal ; cochez-en une quand le vrai service peut l'exécuter à nouveau, comme une recherche envoyée en `POST`, ou la plupart des appels SOAP.
- **Les identifiants de l'application ne sont pas envoyés**, puisque le journal ne les garde pas. Quand le vrai service en demande, écrivez l'`Authorization` qu'il attend : elle ne sert qu'à cette comparaison, et n'est pas gardée.
- Un endroit où l'un des côtés a `null`, une liste vide ou un élément vide n'est pas une différence : une autre réponse le dirait.
- Une comparaison envoie trois requêtes différentes par règle et vingt en tout, les plus récentes, en 30 secondes, et seulement là où [`PROXY_ALLOWED_TARGETS`](../../README.fr.md#configuration) laisse aller un proxy. Elle n'est pas un appel de l'application : le journal, les comptes et les états ne bougent pas.

```bash
curl -X POST http://localhost:7342/api/services/orders/drift \
  -H 'Content-Type: application/json' -d '{"methods": ["POST"], "authorization": "Bearer …"}'   # ou {}
```

## Filtres

Au-dessus de la liste, les entrées se restreignent par service, mode, statut, période (la dernière minute, les cinq dernières minutes ou la dernière heure) et par un texte que contient le chemin. Le bouton « Effacer » dit combien de filtres sont posés et les retire tous. Les filtres restent posés tant que la page est ouverte : quitter le journal, par exemple pour changer la règle du service qu'il montre, puis y revenir les garde. Ils ne sont jamais écrits dans le stockage du navigateur, puisqu'un chemin peut contenir un identifiant, et un rechargement de la page les oublie. Le journal des messages Kafka garde ses propres filtres de la même façon.

## Une réponse envoyée en server-sent events

Une requête qui reçoit des [server-sent events](responses-and-templates.md#server-sent-events--une-réponse-envoyée-événement-par-événement) est notée une fois, à l'ouverture de son flux, et son entrée se remplit au fil du flux. Son détail dit combien d'événements de la règle sont partis et où en est le flux : encore ouvert, terminé après son dernier événement, coupé par sa règle, ou quitté par le client avant la fin ; en dessous viennent les événements envoyés, dans l'ordre, avec leur nom et leurs données. Quand leurs données dépasseraient la taille d'un corps noté (`REQUEST_LOG_MAX_BODY_SIZE`), les événements suivants sont comptés mais pas gardés.

## Prérequis et limites

- Aucun prérequis : disponible dans toutes les installations, alimenté dès qu'une requête arrive.
- Seules les **200 requêtes les plus récentes** sont conservées, ou jusqu'à 10 000 avec `REQUEST_LOG_MAX_ENTRIES` (le journal n'est pas un historique permanent) ; les plus anciennes sont retirées. Pour un test qui affirme un appel, voir [Vérifier ce que l'application a appelé](verify-calls.md).
- Un corps volumineux est tronqué dans le journal au-delà d'une taille fixée (`REQUEST_LOG_MAX_BODY_SIZE`, 16 Kio par défaut) ; les autres informations (méthode, en-têtes, paramètres) sont toujours complètes.
- Les identifiants ne sont jamais conservés : les valeurs de `Authorization`, `Cookie`, `Set-Cookie`, des en-têtes de clé d'API et de tout en-tête listé dans `REDACT_HEADERS` s'affichent `[redacted]`.
- Une requête relayée par un service en mode proxy (aucune règle évaluée) n'a pas de détail conservé, pour ne pas ralentir ce chemin : seul le fait que l'appel a eu lieu est journalisé.
- Avec l'authentification, chaque utilisateur ne voit que les entrées des services auxquels il a accès, et ne vide que celles-là.
- Les entrées d'un service partent avec lui quand il est supprimé, renommé ou changé de groupe, ou quand son groupe est renommé ou supprimé, et toutes partent quand la configuration est remplacée en entier : un service créé plus tard sous le même nom ne les montre pas.
