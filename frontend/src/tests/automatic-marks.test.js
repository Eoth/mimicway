import { describe, it, expect } from 'vitest';
import { withoutMarks, keepMark } from '../lib/automatic-marks.js';

const mark = { observation: { name: 'directory', group_name: 'team-a' }, fingerprint: 'f' };

describe('the marks of automatic mode', () => {
  it('a copy of a service carries no mark, nor do its rules', () => {
    const service = { name: 'Orders', automatic: mark, rules: [{ name: 'r', automatic: mark }, { name: 'mine' }] };
    expect(withoutMarks(service)).toEqual({ name: 'Orders', rules: [{ name: 'r' }, { name: 'mine' }] });
    expect(service.automatic).toBe(mark);
  });

  it('an edit keeps the mark of what it edits, and adds none', () => {
    expect(keepMark({ name: 'changed' }, { name: 'r', automatic: mark })).toEqual({ name: 'changed', automatic: mark });
    expect(keepMark({ name: 'new' }, null)).toEqual({ name: 'new' });
    expect(keepMark({ name: 'new' }, { name: 'mine' })).toEqual({ name: 'new' });
  });
});
