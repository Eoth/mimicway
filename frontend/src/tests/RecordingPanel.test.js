import { render, fireEvent, waitFor } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import RecordingPanel from '../lib/components/RecordingPanel.svelte';
import { notifySpy } from './helpers/notify-spy.js';
import { discardRecording, getRecording, saveRecording, startRecording } from '../lib/api.js';

vi.mock('../lib/api.js', () => ({
  startRecording: vi.fn(),
  discardRecording: vi.fn(),
  getRecording: vi.fn(),
  saveRecording: vi.fn(),
}));

const none = {
  recording: false,
  calls: 0,
  requests: 0,
  changed: 0,
  ambiguous: 0,
  partly_asked: 0,
  left_out: {},
  rule_count: 0,
  rules: [],
  existing_rules: 0,
  covered_rules: 0,
  refusal: null,
  refusal_replacing: null,
};

const query = (key, value) => ({ source: { type: 'QueryParam', key }, operator: { type: 'Eq', value } });

const rule = (sub_path, all_of = [], calls = 1) => ({
  method: 'GET',
  sub_path,
  conditions: { all_of, any_of: [] },
  status: 200,
  size: 2,
  calls,
  redirected_to: [],
});

const held = (more = {}) => ({
  ...none,
  recording: true,
  calls: 3,
  requests: 2,
  rule_count: 2,
  rules: [rule('/quote', [query('id', '1'), query('lang', 'fr')], 2), rule('/list')],
  ...more,
});

function open(props = {}) {
  const onNotify = notifySpy();
  const onServicesChanged = vi.fn();
  return {
    onNotify,
    onServicesChanged,
    ...render(RecordingPanel, { props: { serviceName: 'a', groupName: 'g', onNotify, onServicesChanged, ...props } }),
  };
}

beforeEach(() => {
  vi.resetAllMocks();
  getRecording.mockResolvedValue(none);
  startRecording.mockResolvedValue(null);
  discardRecording.mockResolvedValue(null);
});

describe('RecordingPanel', () => {
  it('offers to record, and shows what the server holds once it records', async () => {
    const { findByTestId, queryByTestId } = open();
    const start = await findByTestId('recording-start-button-a');
    expect(queryByTestId('recording-status-a')).toBeNull();

    getRecording.mockResolvedValue(held({ calls: 0, requests: 0, rule_count: 0, rules: [] }));
    await fireEvent.click(start);

    expect(startRecording).toHaveBeenCalledWith('a', 'g');
    expect((await findByTestId('recording-empty-a')).textContent).toContain('Nothing recorded yet');
    expect(queryByTestId('recording-mock-button-a')).toBeNull();
    expect(queryByTestId('recording-start-button-a')).toBeNull();
  });

  it('lists the rules the recording would become, with what they ask, and the calls left out with their reason', async () => {
    getRecording.mockResolvedValue(
      held({ changed: 2, ambiguous: 1, partly_asked: 3, left_out: { not_text: 2, encoded: 1 } }),
    );
    const { findByTestId, getByTestId } = open();

    const rules = [...(await findByTestId('recording-rules-a')).querySelectorAll('li')].map((li) =>
      li.textContent.replace(/\s+/g, ' ').trim(),
    );
    expect(rules).toHaveLength(2);
    expect(rules[0]).toMatch(/^GET \/quote 200 if .*id.*1.* and .*lang.*fr.* \(2 calls\)$/);
    expect(rules[1]).toBe('GET /list 200 no condition (1 call)');
    expect(getByTestId('recording-changed-a').textContent).toContain('2 times');
    expect(getByTestId('recording-ambiguous-a').textContent).toContain('One request differs from another one only by');
    expect(getByTestId('recording-partly-a').textContent).toContain('The rules of 3 requests ask for less');
    const leftOut = getByTestId('recording-left-out-a').textContent;
    expect(leftOut).toContain('2 calls: the answer is not text');
    expect(leftOut).toContain('1 call: the backend compressed its answer');
  });

  it('says how many rules it does not list', async () => {
    getRecording.mockResolvedValue(
      held({ rule_count: 300, rules: Array.from({ length: 50 }, (_, i) => rule(`/r${i}`)) }),
    );
    const { findByTestId, getByText } = open();
    expect((await findByTestId('recording-rules-a')).querySelectorAll('li')).toHaveLength(20);
    expect(getByText('And 280 more.')).toBeTruthy();
  });

  it('saves the rules and switches the service to mock mode, then asks for the services again', async () => {
    getRecording.mockResolvedValueOnce(held());
    saveRecording.mockResolvedValue({ rules_added: 2, rules_removed: 0, rules_covered: 0, mocked: true });
    const { findByTestId, onNotify, onServicesChanged } = open();

    await fireEvent.click(await findByTestId('recording-mock-button-a'));

    await waitFor(() => expect(onServicesChanged).toHaveBeenCalledTimes(1));
    expect(saveRecording).toHaveBeenCalledWith('a', 'g', { replace: false, mock: true });
    expect(onNotify.texts).toHaveBeenCalledWith('2 rules recorded: a now answers without its backend.', 'success');
    await findByTestId('recording-start-button-a');
  });

  it('asks what becomes of the rules the service has, and replaces them only when told to', async () => {
    getRecording.mockResolvedValue(held({ existing_rules: 4, covered_rules: 1 }));
    saveRecording.mockResolvedValue({ rules_added: 2, rules_removed: 4, rules_covered: 0, mocked: false });
    const { findByTestId, getByTestId, getByText } = open();

    const replace = await findByTestId('recording-replace-a');
    expect(replace.checked).toBe(false);
    expect(getByText(/Keep them first: 1 recorded rule would never answer/)).toBeTruthy();
    await fireEvent.click(replace);
    await fireEvent.click(getByTestId('recording-save-button-a'));

    await waitFor(() => expect(saveRecording).toHaveBeenCalledWith('a', 'g', { replace: true, mock: false }));
  });

  it('keeps the recording on screen, with the reason, when the server refuses to save it', async () => {
    getRecording.mockResolvedValue(held());
    saveRecording.mockRejectedValue(new Error('refused'));
    const { findByTestId, getByTestId, onServicesChanged } = open();

    await fireEvent.click(await findByTestId('recording-save-button-a'));

    expect((await findByTestId('recording-error-a')).textContent).toContain('refused');
    expect(getByTestId('recording-rules-a')).toBeTruthy();
    expect(onServicesChanged).not.toHaveBeenCalled();
  });

  it('says beforehand why the server would refuse to save, for the choice made', async () => {
    getRecording.mockResolvedValue(held({ existing_rules: 999, refusal: 'over the limit of 1000' }));
    const { findByTestId, getByTestId, queryByTestId } = open();
    expect((await findByTestId('recording-refusal-a')).textContent).toContain('over the limit of 1000');
    await fireEvent.click(getByTestId('recording-replace-a'));
    expect(queryByTestId('recording-refusal-a')).toBeNull();
  });

  it('says how many calls came during the save, which no rule stands for', async () => {
    getRecording.mockResolvedValueOnce(held());
    saveRecording.mockResolvedValue({ rules_added: 2, calls_missed: 3, mocked: true });
    const { findByTestId, onNotify } = open();
    await fireEvent.click(await findByTestId('recording-mock-button-a'));
    await waitFor(() => expect(onNotify.texts).toHaveBeenCalledTimes(2));
    expect(onNotify.texts).toHaveBeenLastCalledWith(
      '3 calls came while the recording was being saved: no rule stands for them.',
      'warning',
    );
  });

  it('never shows the recording of a service for another one', async () => {
    let answerForA;
    getRecording.mockImplementation((name) =>
      name === 'a' ? new Promise((resolve) => (answerForA = resolve)) : Promise.resolve(none),
    );
    const { rerender, findByTestId, queryByTestId } = open();
    await rerender({ serviceName: 'b' });
    await findByTestId('recording-start-button-b');
    answerForA(held());
    await new Promise((resolve) => setTimeout(resolve));
    expect(queryByTestId('recording-status-b')).toBeNull();
    expect(getRecording).toHaveBeenLastCalledWith('b', 'g');
  });

  it('clears what it showed as soon as another service is opened', async () => {
    getRecording.mockImplementation((name) => (name === 'a' ? Promise.resolve(held()) : new Promise(() => {})));
    const { rerender, findByTestId, queryByTestId } = open();
    await findByTestId('recording-mock-button-a');
    await rerender({ serviceName: 'b' });
    expect(queryByTestId('recording-mock-button-b')).toBeNull();
  });

  it('is not shown for a service in mock mode, but while a recording of it goes on', async () => {
    const { rerender, findByTestId, queryByTestId } = open({ isMocked: true });
    await waitFor(() => expect(getRecording).toHaveBeenCalled());
    await new Promise((resolve) => setTimeout(resolve));
    expect(queryByTestId('recording-panel-a')).toBeNull();
    getRecording.mockResolvedValue(held());
    await rerender({ serviceName: 'b' });
    expect(await findByTestId('recording-discard-button-b')).toBeTruthy();
  });

  it('says to which services a rule sends the application', async () => {
    getRecording.mockResolvedValue(
      held({ rules: [{ ...rule('/list'), redirected_to: [{ name: 'stock', group_name: null }] }, rule('/x')] }),
    );
    const { findByTestId, queryByTestId } = open();
    expect((await findByTestId('recording-redirect-a-0')).textContent).toContain('the service stock in Mimicway');
    expect(queryByTestId('recording-redirect-a-1')).toBeNull();
  });
});
