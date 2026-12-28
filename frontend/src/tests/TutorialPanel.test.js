import { render, fireEvent, waitFor } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import TutorialPanel from '../lib/components/TutorialPanel.svelte';
import firstMock from '../tutorial/first-mock.json';
import { isTutorialOff, tutorialProgress, saveTutorialProgress } from '../lib/tutorial-state.js';
import * as api from '../lib/api.js';

vi.mock('../lib/api.js');

// The whole walk, with a real server, by keyboard: e2e/tutorial.spec.js. Here: what the panel must never do, and what
// it keeps between two openings.
const rule = (name) => ({ name, method: 'GET', conditions: { all_of: [], any_of: [] }, response: {} });
const theirs = {
  name: 'first-mock',
  group_name: null,
  listen_path: '/orders',
  real_target_url: 'http://10.0.0.1',
  is_mocked: true,
  rules: [rule('their-rule')],
};

let services;
const find = (name, group = null) => services.findIndex((s) => s.name === name && (s.group_name ?? null) === group);
const byId = (container, id) => container.querySelector(`[data-testid="tutorial-${id}"]`);

async function press(container, id = 'action-button') {
  await fireEvent.click(byId(container, id));
}
/** Presses the main button, and waits for its action to be done. */
async function act(container) {
  await press(container);
  await waitFor(() => expect(byId(container, 'done')).toBeInTheDocument());
}

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  services = [structuredClone(theirs)];
  api.getServices.mockImplementation(async () => structuredClone(services));
  api.getService.mockImplementation(async (name, group) => structuredClone(services[find(name, group)]));
  api.createService.mockImplementation(async (service) => {
    services.push(structuredClone(service));
    return service;
  });
  api.updateService.mockImplementation(async (name, group, service) => {
    services[find(name, group)] = structuredClone(service);
    return service;
  });
  api.deleteService.mockImplementation(async (name, group) => {
    services.splice(find(name, group), 1);
  });
  vi.stubGlobal(
    'fetch',
    vi.fn(async () => new Response('{"discount":20}')),
  );
});
afterEach(() => vi.unstubAllGlobals());

describe('TutorialPanel', () => {
  it('takes the focus on its heading, and announces its steps politely', async () => {
    const { container } = render(TutorialPanel);
    await waitFor(() => expect(document.activeElement).toBe(container.querySelector('h2')));
    expect(byId(container, 'panel').tagName).toBe('SECTION');
    expect(byId(container, 'panel')).toHaveAccessibleName('Tutorial: a first mock');
    expect(byId(container, 'step')).toHaveAttribute('aria-live', 'polite');
  });

  it('changes the demo service only, under a free name, up to its deletion', async () => {
    const { container } = render(TutorialPanel);
    await act(container);
    for (let i = 1; i < firstMock.steps.length; i += 1) {
      await press(container);
      await waitFor(() => expect(byId(container, 'done')).not.toBeInTheDocument());
      await act(container);
    }
    expect(services[0]).toEqual(theirs);
    expect(services[1].name).toBe('first-mock-2');
    expect(services[1].rules.map((r) => r.name)).toEqual(['vip-customer', 'any-customer']);
    expect(fetch.mock.calls.map(([url]) => url)).toEqual([
      '/first-mock-2/customers/42',
      '/first-mock-2/customers/42?plan=vip',
    ]);

    await press(container);
    await waitFor(() => expect(document.activeElement).toBe(byId(container, 'question')));
    await press(container, 'delete-button');
    await waitFor(() => expect(services).toEqual([theirs]));
    expect(tutorialProgress()).toBeNull();
  });

  it('leaves alone a service that took the name of the demo, and starts again', async () => {
    saveTutorialProgress({ step: 'rule', service: { name: 'first-mock', group_name: null } });
    const { container } = render(TutorialPanel);
    await waitFor(() => expect(byId(container, 'notice')).toBeInTheDocument());
    expect(byId(container, 'step')).toHaveTextContent('Step 1 of 5');
    expect(services).toEqual([theirs]);
  });

  it('does not delete a service that took the name of the demo while the panel was open', async () => {
    services = [];
    const onClose = vi.fn();
    const { container } = render(TutorialPanel, { props: { onClose } });
    await act(container);
    services = [structuredClone(theirs)];
    await press(container, 'close-button');
    await waitFor(() => expect(byId(container, 'delete-button')).toBeInTheDocument());
    await press(container, 'delete-button');
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(services).toEqual([theirs]);
  });

  it('starts again when the demo was removed between two steps, without calling its address', async () => {
    const { container } = render(TutorialPanel);
    await act(container);
    await press(container);
    services = [structuredClone(theirs)];
    await waitFor(() => expect(byId(container, 'step')).toHaveTextContent('Step 2 of 5'));
    await press(container);
    await waitFor(() => expect(byId(container, 'notice')).toBeInTheDocument());
    expect(fetch).not.toHaveBeenCalled();
  });

  it('reopens where it stopped, without asking twice for what is saved', async () => {
    const first = render(TutorialPanel);
    await act(first.container);
    await press(first.container);
    await act(first.container);
    await press(first.container);
    await waitFor(() => expect(byId(first.container, 'step')).toHaveTextContent('Step 3 of 5'));
    await act(first.container);
    first.unmount();

    const { container } = render(TutorialPanel);
    await waitFor(() => expect(byId(container, 'step')).toHaveTextContent('Step 3 of 5'));
    expect(byId(container, 'done')).toBeInTheDocument();
    expect(api.updateService).toHaveBeenCalledTimes(1);
  });

  it.each(['nonsense', '{"step":"gone","service":{"name":"x"}}', '{"step":"rule"}', '[]', 'null'])(
    'starts at the first step when what is kept is %s',
    async (kept) => {
      localStorage.setItem('mimicway-tutorial', kept);
      const { container } = render(TutorialPanel);
      await waitFor(() => expect(byId(container, 'step')).toHaveTextContent('Step 1 of 5'));
      expect(byId(container, 'error')).not.toBeInTheDocument();
    },
  );

  it('is turned off for good, keeping the demo service when the user keeps it', async () => {
    const onClose = vi.fn();
    const { container } = render(TutorialPanel, { props: { onClose } });
    await act(container);
    await press(container, 'off-button');
    await waitFor(() => expect(byId(container, 'keep-button')).toBeInTheDocument());
    expect(isTutorialOff()).toBe(false);
    await press(container, 'keep-button');
    expect(isTutorialOff()).toBe(true);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(services).toHaveLength(2);
  });

  it('says why an action failed, and stays on its step', async () => {
    api.createService.mockRejectedValue(new Error('no right to create a service'));
    const { container } = render(TutorialPanel);
    await press(container);
    await waitFor(() => expect(byId(container, 'error')).toHaveTextContent('no right to create a service'));
    expect(byId(container, 'step')).toHaveTextContent('Step 1 of 5');
    expect(byId(container, 'action-button')).toHaveTextContent('Create the demo service');
  });

  it('creates the demo in the group it is given, and calls it under the code of that group', async () => {
    const { container } = render(TutorialPanel, { props: { groupName: 'team', codeOf: () => 'c0de' } });
    await act(container);
    expect(services[1].group_name).toBe('team');
    await press(container);
    await act(container);
    expect(fetch.mock.calls[0][0]).toBe('/c0de/first-mock-2/customers/42');
  });

  it('holds no step of its own: another scenario gives other steps', async () => {
    const scenario = {
      service: { ...firstMock.service, name: 'other' },
      steps: [{ ...firstMock.steps[0], title: 'Only step', done: { text: 'Made.', target: 'service-card-{service}' } }],
    };
    const { container } = render(TutorialPanel, { props: { scenario } });
    expect(byId(container, 'step')).toHaveTextContent('Step 1 of 1: Only step');
    await act(container);
    expect(byId(container, 'action-button')).toHaveTextContent('Finish');
    expect(document.head.textContent).toContain('service-card-other');
  });
});
