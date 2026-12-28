// The situations of a group and their fields in its form (components/SituationFields.svelte): for each rule of the
// group that has scenarios, the one it answers with, or its usual response.
import { say } from './i18n.svelte.js';

const keyOf = ({ service, rule }) => JSON.stringify([service, rule]);

/** `chosen`: the name of a scenario by rule; none: its usual response. */
export const toField = ({ name = '', answers = [] } = {}) => ({
  name,
  chosen: Object.fromEntries(answers.map((answer) => [keyOf(answer), answer.scenario])),
});

export function fromField({ name, chosen }) {
  const said = Object.entries(chosen).filter(([, scenario]) => scenario);
  const answers = said.map(([key, scenario]) => {
    const [service, rule] = JSON.parse(key);
    return { service, rule, scenario };
  });
  return { name: name.trim(), answers };
}

/**
 * The rules to choose for: those of these services that have scenarios, then those that the field names and that are
 * not there any more, or no longer have this scenario (`lost`).
 */
export function choicesOf(services, { chosen }) {
  const choices = services.flatMap((service) =>
    (service.rules ?? [])
      .filter((rule) => rule.scenarios?.length)
      .map((rule) => {
        const key = keyOf({ service: service.name, rule: rule.name });
        const names = rule.scenarios.map(({ name }) => name);
        const lost = chosen[key] && !names.includes(chosen[key]) ? chosen[key] : null;
        return { key, service: service.name, rule: rule.name, names, lost, relays: rule.action === 'proxy' };
      })
      // One that passes the call on answers with none of them.
      .filter(({ key, relays }) => !relays || chosen[key]),
  );
  const known = new Set(choices.map(({ key }) => key));
  const gone = Object.entries(chosen).filter(([key, scenario]) => scenario && !known.has(key));
  return [
    ...choices,
    ...gone.map(([key, lost]) => {
      const [service, rule] = JSON.parse(key);
      return { key, service, rule, names: [], lost };
    }),
  ];
}

/** Why these fields make no situations, or null. */
export function refusalOf(fields) {
  const names = fields.map(({ name }) => name.trim());
  const twice = names.find((name, at) => names.indexOf(name) !== at);
  return twice === undefined ? null : say('Two situations have the name "{0}".', twice);
}
