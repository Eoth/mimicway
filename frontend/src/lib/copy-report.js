// What the server says of a line of the log and of the rules of its service, and the report that holds it
// (problem-report.js). Shared by the panel "Why this answer" (AnswerExplanation.svelte), which reads every rule, and
// by the rule tester, which reads the one being edited. Loaded with either, when the user asks for it.
import { explainAnswer, getGroups, getService, getVersion } from './api.js';
import { faultText } from './faults.js';
import { requestOf, writeReport } from './problem-report.js';
import { rulePath, ruleSentence } from './rule-sentence.js';
import { t } from './i18n.svelte.js';
import { inReach, tablesRead } from './tables.js';

/**
 * The verdict of the rules as they are saved now, on the request of a line. With `ruleName`, that rule alone;
 * otherwise the one that answered, or the nearest.
 */
export async function explainLine(log, ruleName = null) {
  const request = requestOf(log);
  if (!request) return {};
  const [service, groups, about] = await Promise.all([
    getService(log.service_name, log.group_name ?? null),
    log.group_name ? getGroups() : [],
    getVersion().catch(() => null),
  ]);
  const group = groups.find((g) => g.name === log.group_name);
  const rules = (service.rules ?? []).filter((rule) => ruleName === null || rule.name === ruleName);
  const { explanation } = await explainAnswer({
    rules,
    answered: ruleName ?? log.rule_matched ?? null,
    tables: tablesRead(inReach(service.tables, group?.tables), rules),
    request,
  });
  const path = explanation && rulePath(service, group?.code ?? '', explanation.rule.sub_path);
  return { request, explanation, path, version: about?.version ?? '' };
}

/** Copies the report of what `explainLine` said of a line; false when the browser does not let a page copy. */
export async function copyReport(log, { request, explanation, path, version }) {
  const text = writeReport({
    request,
    explanation,
    about: {
      version,
      service: log.group_name ? `${log.group_name}/${log.service_name}` : log.service_name,
      answer: [
        `${log.status} (${log.mode})`,
        log.fault && faultText(log.fault),
        log.scenario && t('scenario {0}', log.scenario),
      ]
        .filter(Boolean)
        .join(', '),
      sentence: explanation ? ruleSentence(explanation.rule, path) : '',
    },
  });
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}
