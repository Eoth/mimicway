// The situations of a group in its form and in the bar. What each request gets is judged by
// src/server/situations/tests.rs.
import { render, fireEvent, waitFor } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import GroupManager from '../lib/components/GroupManager.svelte';
import SituationBar from '../lib/components/SituationBar.svelte';
import { partOf } from '../lib/export-file.js';
import { choicesOf, fromField, toField } from '../lib/situations.js';
import { getGroups, getSituationsOn, turnSituationOn, updateGroupSituations } from '../lib/api.js';

vi.mock('../lib/api.js');

const rule = (name, ...scenarios) => ({ name, action: 'mock', scenarios: scenarios.map((name) => ({ name })) });
const services = [
  { name: 'bank', group_name: 'Shops', rules: [rule('pay', 'refused', 'slow'), rule('list')] },
  { name: 'shop', group_name: 'Shops', rules: [rule('buy', 'closed')] },
];
const answer = (service, rule, scenario) => ({ service, rule, scenario });
const down = { name: 'down', answers: [answer('bank', 'pay', 'refused'), answer('shop', 'gone', 'x')] };
const group = { name: 'Shops', code: 'shops', admins: [], members: [], situations: [down] };

beforeEach(() => vi.resetAllMocks());

describe('the form of the situations', () => {
  it('chooses among the rules that have scenarios, and names what is not there any more', () => {
    const field = toField(down);
    expect(fromField(field)).toEqual(down);
    expect(choicesOf(services, field).map(({ rule, names, lost }) => [rule, names, lost])).toEqual([
      ['pay', ['refused', 'slow'], null],
      ['buy', ['closed'], null],
      ['gone', [], 'x'],
    ]);
    const lost = toField({ name: 'a', answers: [answer('bank', 'pay', 'old')] });
    expect(choicesOf(services, lost)[0].lost).toBe('old');
  });

  it('saves the situations of the group alone, and refuses two of one name', async () => {
    getGroups.mockResolvedValue([group]);
    updateGroupSituations.mockImplementation(async (_, situations) => ({ ...group, situations }));
    const { findByTestId, getByTestId, findByText } = render(GroupManager, { props: { services } });
    await fireEvent.click(await findByTestId('group-manager-manage-button-Shops'));
    await fireEvent.change(await findByTestId('situation-0-shop-gone'), { target: { value: '' } });
    await fireEvent.change(getByTestId('situation-0-shop-buy'), { target: { value: 'closed' } });
    await fireEvent.click(getByTestId('situation-add-button'));
    await waitFor(() => expect(getByTestId('situation-name-1')).toHaveFocus());
    await fireEvent.input(getByTestId('situation-name-1'), { target: { value: 'down ' } });
    await fireEvent.submit(getByTestId('situation-form'));
    await findByText('Two situations have the name "down".');
    expect(updateGroupSituations).not.toHaveBeenCalled();
    // Closed, then opened again: nothing is lost.
    for (let i = 0; i < 2; i += 1) await fireEvent.click(getByTestId('group-manager-manage-button-Shops'));
    expect(await findByTestId('situation-name-1')).toHaveValue('down ');
    await fireEvent.click(getByTestId('situation-remove-1'));
    await fireEvent.submit(getByTestId('situation-form'));
    const answers = [answer('bank', 'pay', 'refused'), answer('shop', 'buy', 'closed')];
    await waitFor(() => expect(updateGroupSituations).toHaveBeenCalledWith('Shops', [{ name: 'down', answers }]));
    // Saved, then changed by somebody else: no draft of it comes back.
    const theirs = { ...group, situations: [{ name: 'theirs', answers: [] }] };
    updateGroupSituations.mockResolvedValue(theirs);
    await fireEvent.submit(getByTestId('situation-form'));
    await waitFor(() => expect(updateGroupSituations).toHaveBeenCalledTimes(2));
    for (let i = 0; i < 2; i += 1) await fireEvent.click(getByTestId('group-manager-manage-button-Shops'));
    expect(await findByTestId('situation-name-0')).toHaveValue('theirs');
  });

  it('keeps what is typed while a save is on its way, in this group and in another one', async () => {
    const named = (name, situation) => ({ ...group, name, situations: [{ name: situation, answers: [] }] });
    getGroups.mockResolvedValue([named('A', 'one'), named('B', 'b1')]);
    let answer;
    updateGroupSituations.mockReturnValue(new Promise((resolve) => (answer = resolve)));
    const { findByTestId, getByTestId } = render(GroupManager, { props: { services } });
    await findByTestId('group-manager-manage-button-A');
    const manage = (name) => fireEvent.click(getByTestId(`group-manager-manage-button-${name}`));
    const type = (value) => fireEvent.input(getByTestId('situation-name-0'), { target: { value } });
    const shows = (value) => waitFor(() => expect(getByTestId('situation-name-0')).toHaveValue(value));
    await manage('A');
    await shows('one');
    await type('two');
    await fireEvent.submit(getByTestId('situation-form'));
    await waitFor(() => expect(updateGroupSituations).toHaveBeenCalled());
    await type('three');
    await manage('B');
    await shows('b1');
    await type('b-draft');
    answer(named('A', 'two'));
    await new Promise((resolve) => setTimeout(resolve, 10));
    await manage('A');
    await shows('three');
    await manage('B');
    await shows('b-draft');
  });

  it('says of a rule that relays now that it is there', () => {
    const relayed = [{ name: 'bank', rules: [{ ...rule('pay', 'refused'), action: 'proxy' }] }];
    const choices = choicesOf(relayed, toField(down)).map(({ rule, names, lost }) => [rule, names, lost]);
    expect(choices).toEqual([
      ['pay', ['refused'], null],
      ['gone', [], 'x'],
    ]);
    expect(choicesOf(relayed, toField())).toEqual([]);
  });

  it('exports a service with its part of the situations', () => {
    const [exported] = partOf([services[0]], group).groups;
    expect(exported.situations).toEqual([{ name: 'down', answers: [down.answers[0]] }]);
    expect(partOf([{ name: 'other', rules: [] }], group).groups[0]).not.toHaveProperty('situations');
  });
});

describe('the bar of the situations', () => {
  it('switches in one click, and stays on every screen while one is on', async () => {
    getSituationsOn.mockResolvedValue({});
    turnSituationOn.mockResolvedValue({});
    const groups = [group, { name: 'Quiet', situations: [] }];
    const { findByTestId, getByTestId, queryByTestId, rerender } = render(SituationBar, { props: { groups } });
    const usual = await findByTestId('situation-button-Shops-');
    expect(usual).toHaveAttribute('aria-pressed', 'true');
    expect(queryByTestId('situation-bar-Quiet')).toBeNull();
    await fireEvent.click(getByTestId('situation-button-Shops-down'));
    expect(turnSituationOn).toHaveBeenCalledWith('Shops', 'down');
    await waitFor(() => expect(usual).toHaveAttribute('aria-pressed', 'false'));

    getSituationsOn.mockResolvedValue({ Shops: 'down' });
    await rerender({ screen: 'logs' });
    await fireEvent.click(getByTestId('situation-button-Shops-'));
    expect(turnSituationOn).toHaveBeenLastCalledWith('Shops', null);
    await waitFor(() => expect(queryByTestId('situation-bar-Shops')).toBeNull());

    // Turned on by somebody else, then read again; a refusal is said.
    await rerender({ screen: 'detail' });
    await findByTestId('situation-bar-Shops');
    const onNotify = vi.fn();
    await rerender({ onNotify });
    turnSituationOn.mockRejectedValue(new Error('no'));
    await fireEvent.click(getByTestId('situation-button-Shops-'));
    await waitFor(() => expect(onNotify).toHaveBeenCalled());
    expect(getByTestId('situation-button-Shops-down')).toHaveAttribute('aria-pressed', 'true');
  });

  it('stays on the last of two clicks, and says when it goes', async () => {
    getSituationsOn.mockResolvedValue({});
    const waiting = [];
    turnSituationOn.mockImplementation(() => new Promise((resolve) => waiting.push(resolve)));
    const two = { name: 'constructor', situations: [down, { name: 'open', answers: [] }] };
    const onNotify = vi.fn();
    const { findByTestId, getByTestId, queryByTestId, rerender } = render(SituationBar, {
      props: { groups: [two], onNotify },
    });
    await fireEvent.click(await findByTestId('situation-button-constructor-down'));
    await fireEvent.click(getByTestId('situation-button-constructor-open'));
    // The second is sent once the first is answered: the server hears them in the order of the clicks.
    expect(waiting).toHaveLength(1);
    waiting[0]();
    await waitFor(() => expect(waiting).toHaveLength(2));
    waiting[1]();
    await waitFor(() =>
      expect(getByTestId('situation-button-constructor-open')).toHaveAttribute('aria-pressed', 'true'),
    );
    expect(onNotify).not.toHaveBeenCalled();
    getSituationsOn.mockResolvedValue({ constructor: 'open' });
    await rerender({ screen: 'logs' });
    await fireEvent.click(getByTestId('situation-button-constructor-'));
    await waitFor(() => expect(waiting).toHaveLength(3));
    waiting[2]();
    await waitFor(() => expect(queryByTestId('situation-bar-constructor')).toBeNull());
    expect(onNotify).toHaveBeenCalledWith(expect.anything(), 'success');
    // A group whose name is that of a property of any object has none on.
    getSituationsOn.mockResolvedValue({});
    await rerender({ screen: 'detail' });
    expect(queryByTestId('situation-bar-constructor')).toBeNull();
  });
});
