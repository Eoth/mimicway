[English](../en/frozen-time.md)

# Figer ou décaler l'heure des réponses

Une réponse qui donne la date du jour change chaque jour : un test qui la compare à une copie enregistrée échoue le lendemain matin, et personne ne peut tester la fin du mois avant qu'elle arrive. Mimicway peut répondre **comme s'il était une autre heure**, pour une requête ou pour tout un service.

## Dire l'heure

| Écrit | Sens |
|---|---|
| `2026-12-31T10:00:00Z` | Toujours cet instant. Un décalage est lu aussi (`+02:00`) ; sans lui, l'heure est en UTC. |
| `2026-12-31` | Toujours ce jour, à minuit UTC. |
| `+2d`, `-1h30m` | L'heure réelle, deux jours plus tard, ou une heure et demie plus tôt. Les unités sont `d` (jours), `h`, `m` et `s`, dans cet ordre. |

**Pour une requête**, à l'un de ces endroits, lus dans cet ordre :

```bash
curl -H 'X-Mimicway-Time: 2026-12-31T10:00:00Z' http://localhost:7342/bank/payments/7
curl 'http://localhost:7342/bank/payments/7?mimicway-time=2026-12-31'
curl -b 'mimicway-time=2026-12-31' http://localhost:7342/bank/payments/7
```

Rien ne change sur le serveur : deux séries de tests vivent à deux heures différentes au même moment.

**Pour tout un service**, dans son formulaire : **« Heure des réponses (facultatif) »**. La page du service l'affiche alors. Une requête qui dit sa propre heure la reçoit quand même ; `X-Mimicway-Time: +0s` donne l'heure réelle.

## Ce qui suit cette heure

- Les variables `{{now_iso}}`, `{{now_ms}}` et `{{now_epoch}}` des [templates](responses-and-templates.md), dans le corps, les en-têtes et les événements d'un flux.
- Les fonctions `now_iso()`, `now_ms()`, `year()`, `date_now()`, `date_past()` et `date_future()` des [scripts](rhai-scripts.md).
- Les dates fictives (`fake.DatePast`, `fake.DateFuture`, `fake.TimestampMs`), comptées à partir d'elle.

La même requête à la même heure figée reçoit les mêmes octets, sauf si sa réponse tire quelque chose au hasard : un `{{uuid}}`, un nom fictif, `{{seq}}`, qui compte les appels. Pour les données fictives, [donnez une graine](responses-and-templates.md) : la valeur ne change plus.

## Prérequis et limites

- Aucun prérequis : disponible dans toutes les installations, pour les règles qui répondent par une réponse simulée. Un appel relayé vers le vrai service porte l'en-tête tel qu'il est venu, et le vrai service en fait ce qu'il veut.
- Une date va de 1970 à 9999. Une requête dont l'heure est illisible reçoit un `400` qui le dit, plutôt qu'une réponse à la mauvaise heure.
- Les délais, le [journal des requêtes](request-log.md) et l'en-tête `Date` que le serveur ajoute gardent l'heure réelle.
- Dans une adresse, `+` s'écrit `%2B` ; une durée sans signe avance, donc `?mimicway-time=2d` vaut `+2d`.
- Les [messages Kafka](kafka-messaging.md) suivent l'heure de leur service. Les éléments d'une [collection](collections.md) contiennent ce qui a été envoyé, quelle que soit l'heure.

Dans le fichier de configuration, ou dans un export, la clé du service est `clock` :

```yaml
clock: 2026-12-31T10:00:00Z
```
