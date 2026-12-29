// The demonstration of the site: a weather application asks for the weather of a city, and the reader chooses who
// answers. The mocks are in weather.json; the words of each state are in languages/, under `state.<id>`.

export const CALL = '/weather/lyon.json';

/** `mocked` is the switch of the service in Mimicway; `scenario` the prepared answer that the request asks for. */
export const STATES = [
  { id: 'real', mocked: false },
  { id: 'storm', mocked: true },
  { id: 'down', mocked: true, scenario: 'down' },
];

/** The call as typed in a terminal, on the instance of the reader. */
export const command = ({ scenario }) =>
  `curl http://localhost:7342${CALL}${scenario ? ` \\\n  -H 'X-Mimicway-Scenario: ${scenario}'` : ''}`;
