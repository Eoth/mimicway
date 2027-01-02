import { render, fireEvent, waitFor } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import AuditLog from '../lib/components/AuditLog.svelte';
import { getAudit, exportAudit } from '../lib/api.js';
import { save } from '../lib/save-file.js';

vi.mock('../lib/api.js');
vi.mock('../lib/save-file.js');

const entry = (seq, more = {}) => ({
  seq,
  at: '2027-01-02T10:00:00.000Z',
  who: { kind: 'user', name: 'marie' },
  via: 'PUT /api/services/users',
  changes: [{ kind: 'service', name: 'users', did: 'changed', diff: '@@ -3,1 +3,1 @@\n-  a: 1\n+  a: 2\n' }],
  ...more,
});
const page = (entries, before = null, kept = true) => ({ entries, before, kept });

describe('AuditLog', () => {
  beforeEach(() => vi.clearAllMocks());

  it('says who changed what, by what call, with the lines that differ', async () => {
    getAudit.mockResolvedValue(page([entry(7)]));
    const { findByTestId } = render(AuditLog);
    const card = await findByTestId('audit-log-entry-7');
    expect(card).toHaveTextContent('marie');
    expect(card).toHaveTextContent('PUT /api/services/users');
    expect(card).toHaveTextContent('Service users changed');
    expect(card.querySelector('pre').textContent).toBe('@@ -3,1 +3,1 @@\n-  a: 1\n+  a: 2\n');
    expect(card.querySelector('.gone')).toHaveTextContent('- a: 1');
    expect(card.querySelector('.put')).toHaveTextContent('+ a: 2');
  });

  it.each([
    [{ kind: 'token', name: 'ci' }, 'API token ci'],
    [{ kind: 'server' }, 'Mimicway itself'],
    [{ kind: 'anonymous' }, 'Someone (authentication is off)'],
  ])('names an author that is no person: %j', async (who, said) => {
    getAudit.mockResolvedValue(page([entry(1, { who })]));
    const { findByText } = render(AuditLog);
    expect(await findByText(said)).toBeInTheDocument();
  });

  it('does not say that nothing changed when the log could not be read', async () => {
    getAudit.mockRejectedValue(new Error('gone'));
    const onNotify = vi.fn();
    const { queryByTestId, queryByText } = render(AuditLog, { onNotify });
    await waitFor(() => expect(onNotify).toHaveBeenCalled());
    await waitFor(() => expect(queryByText('Loading...')).toBeNull());
    expect(queryByTestId('audit-log-empty-message')).toBeNull();
  });

  it('says what an entry leaves out, and the name a service had', async () => {
    const change = { kind: 'service', group: 'b', name: 'n', did: 'changed', was: { group: 'a', name: 'o' }, diff: '' };
    const entries = [
      entry(3, { changes: [{ ...change, cut: true }], more: 4, reordered: true, missed: 2 }),
      { seq: 2, unreadable: true },
    ];
    getAudit.mockResolvedValue(page(entries));
    const { findByTestId, getByTestId } = render(AuditLog);
    const card = await findByTestId('audit-log-entry-3');
    for (const said of [
      'Service b / n changed',
      '(before: a / o)',
      'The rest of the lines is not in the log.',
      'too many for one entry: 4',
      'The order of the services or of the groups changed.',
      'not in the log: 2',
    ]) {
      expect(card).toHaveTextContent(said);
    }
    expect(getByTestId('audit-log-entry-2')).toHaveTextContent('Entry 2 cannot be read.');
  });

  it('asks the older entries on demand, until there are none', async () => {
    getAudit.mockResolvedValueOnce(page([entry(9)], 9)).mockResolvedValueOnce(page([entry(8)]));
    const { findByTestId, queryByTestId } = render(AuditLog);
    await fireEvent.click(await findByTestId('audit-log-older-button'));
    expect(await findByTestId('audit-log-entry-8')).toBeInTheDocument();
    expect(queryByTestId('audit-log-entry-9')).toBeInTheDocument();
    expect(getAudit.mock.calls).toEqual([[null], [9]]);
    expect(queryByTestId('audit-log-older-button')).toBeNull();
  });

  it('saves the whole log as the server keeps it', async () => {
    getAudit.mockResolvedValue(page([entry(1)]));
    exportAudit.mockResolvedValue('{"seq":1}\n');
    const { findByTestId, getByTestId } = render(AuditLog);
    await findByTestId('audit-log-entry-1');
    await fireEvent.click(getByTestId('audit-log-export-button'));
    await waitFor(() =>
      expect(save).toHaveBeenCalledWith('{"seq":1}\n', 'application/x-ndjson', 'mimicway-audit.jsonl'),
    );
  });

  it('says that there is no change yet, or that no log is kept', async () => {
    getAudit.mockResolvedValueOnce(page([])).mockResolvedValueOnce(page([], null, false));
    const first = render(AuditLog);
    expect(await first.findByTestId('audit-log-empty-message')).toBeInTheDocument();
    first.unmount();
    expect(await render(AuditLog).findByTestId('audit-log-off-message')).toBeInTheDocument();
  });
});
