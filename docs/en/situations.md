[Français](../fr/situations.md)

# Switch several services at once: situations

"The bank is down" is not the answer of one rule: the payment is refused, the order stays open, the balance does not come. A **situation** gathers, under one name, the [scenario](scenarios.md) that each of these rules answers with, across the services of a [group](groups.md). One click on the home screen turns it on, another one leaves it.

## Gather the scenarios

1. Write the scenarios in the rules: `unavailable` for the payment of the bank, `waiting` for the order. See [Another answer for the test that asks for it](scenarios.md).
2. On the **"Groups"** screen, **"Manage"** opens the group. Open **"Situations (optional)"** and click **"+ Situation"**.
3. Give it a name, and choose the scenario of each rule concerned. The other rules keep **"Usual response"**.

![Two situations of a group: bank-down gives a scenario to a rule of two services, card-refused to one of them](screenshots/situations-form.png)

Renaming a service, a rule or a scenario in its form renames it in the situations of its group. A rule put in the place of another one, in a list that stays as long, counts as that one renamed. A rule or a scenario that was deleted is marked "not there any more", and its rule gives its usual response.

## Turn one on

On the home screen, each group that has situations shows them:

![The situations of the group Shops: usual responses, bank-down, which is on, and card-refused](screenshots/situations-bar.png)

While a situation is on, it stays in sight on every screen, and **"Usual responses"** leaves it. Through the API:

```bash
curl -X PUT http://localhost:7342/api/groups/Shops/situation \
  -H 'Content-Type: application/json' -d '{"situation": "bank-down"}'   # null to leave it
curl http://localhost:7342/api/situations                               # {"Shops": "bank-down"}
```

## Give each run of tests its own

A situation that is on is the same for everybody. A run of tests names its own in each request, with the header `X-Mimicway-Situation: card-refused`, the parameter `?mimicway-situation=card-refused` or a cookie of that name (see [which one to use](scenarios.md#ask-for-one)): two runs use two situations at the same time.

| The request | The rule answers with |
|---|---|
| Asks for a scenario that the rule has | This scenario |
| Names a situation of the group | The scenario of the rule in it, else its usual response |
| Names a situation that the group does not have, such as `none` | Its usual response, whatever is on |
| Names nothing | The scenario of the rule in the situation that is on, else its usual response |

The details of a request in the [request log](request-log.md) give the scenario and its situation.

In the file of the configuration, in a group:

```json
"situations": [{ "name": "bank-down", "answers": [{ "service": "bank", "rule": "payment", "scenario": "unavailable" }] }]
```

## Requirements and limits

- No requirement: available in every installation, for services in mock mode that belong to a group.
- Writing the situations asks for the right to manage the group; turning one on, only for the right to read it.
- The situation that is on is held in memory. None is on after a restart of Mimicway, when the configuration is replaced, or when the group or the situation itself is renamed.
- A group has at most 50 situations, and 500 rules in all of them. A name follows the rule of those of the [scenarios](scenarios.md).
- [Kafka messages](kafka-messaging.md) get the usual responses.
