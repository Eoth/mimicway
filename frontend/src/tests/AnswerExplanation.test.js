import { render, waitFor, fireEvent } from '@testing-library/svelte';
import { beforeEach, describe, it, expect, vi } from 'vitest';
import AnswerExplanation from '../lib/components/AnswerExplanation.svelte';
import * as api from '../lib/api.js';
import { readReport } from '../lib/problem-report.js';
import { answerApi, explanation, group, mocked } from './helpers/screens.js';

vi.mock('../lib/api.js');

const captured = {
  remaining_path: '/x9',
  path_params: {},
  query_params: {},
  headers: {},
  body: '',
  body_truncated: false,
};
const line = (over) => ({
  service_name: 'b2',
  group_name: null,
  method: 'GET',
  path: '/b2/x9',
  mode: 'no-rule',
  rule_matched: null,
  status: 404,
  captured,
  ...over,
});
const shown = async (log, answer) => {
  if (answer !== undefined) api.explainAnswer.mockResolvedValue({ explanation: answer });
  const view = render(AnswerExplanation, { props: { log } });
  await waitFor(() => expect(view.container.textContent).not.toContain('Loading'));
  return view;
};

describe('why this answer', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    answerApi(api);
  });

  it('asks the server with the rules as they are now, by the group and the name of the service', async () => {
    api.getGroups.mockResolvedValue([group]);
    const view = await shown(line({ group_name: 'g1', rule_matched: 'r1' }));
    expect(api.getService).toHaveBeenCalledWith('b2', 'g1');
    const request = { method: 'GET', path: '/b2/x9', ...captured };
    expect(api.explainAnswer).toHaveBeenCalledWith({ rules: mocked.rules, answered: 'r1', request });
    expect(view.container.textContent).toContain('POST /c0d3e/b2/v1/{n}/x1');
  });

  for (const [name, log, answer, text] of [
    [
      'the rule that answered',
      { rule_matched: 'r1' },
      { ...explanation, outcome: 'matched' },
      'it is the first of the list',
    ],
    ['a rule changed since', { rule_matched: 'r1' }, explanation, 'It has changed since'],
    ['a rule gone', { rule_matched: 'r1' }, null, 'It was renamed or deleted since'],
    ['the nearest rule', {}, explanation, 'here is what kept it from answering'],
    ['a collection beside a rule', { collection: {} }, explanation, 'a collection of the service answered it'],
    ['a collection alone', { collection: {} }, null, 'a collection of the service answered it'],
    ['a rule that would answer now', {}, { ...explanation, outcome: 'matched' }, 'would take it now'],
    ['a verdict nobody can tell', {}, { ...explanation, outcome: 'unknown' }, 'the log does not keep all it reads'],
    ['no rule at all', {}, null, 'this service has none'],
  ]) {
    it(`says ${name}`, async () => {
      const view = await shown(line(log), answer);
      expect(view.getByTestId('answer-explanation').textContent).toContain(text);
    });
  }

  it('asks nothing for a call relayed without being read', async () => {
    const view = await shown(line({ mode: 'proxy', captured: null }));
    expect(view.container.textContent).toContain('relayed to the real service');
    expect(api.getService).not.toHaveBeenCalled();
    expect(view.queryByTestId('report-copy-button')).toBeNull();
  });

  it('copies a report that the rule tester reads', async () => {
    const writeText = vi.fn().mockResolvedValue();
    vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } });
    const view = await shown(line({}), explanation);
    await fireEvent.click(view.getByTestId('report-copy-button'));
    await waitFor(() => expect(writeText).toHaveBeenCalled());
    vi.unstubAllGlobals();
    expect(readReport(writeText.mock.calls[0][0])).toMatchObject({ rule: explanation.rule, service: 'b2' });
  });
});
