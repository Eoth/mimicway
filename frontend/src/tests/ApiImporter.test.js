import { render, fireEvent, waitFor } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import ApiImporter from '../lib/components/ApiImporter.svelte';
import { readOpenApi, readWsdl } from '../lib/api.js';

vi.mock('../lib/api.js');

const rule = (name) => ({
  name,
  method: 'GET',
  sub_path: '/pets',
  action: 'mock',
  conditions: { all_of: [], any_of: [] },
});
const draft = (names, more = {}) => ({
  service: { name: 'pets', listen_path: '', real_target_url: '', is_mocked: true, rules: names.map(rule) },
  skipped: [],
  skipped_more: 0,
  ...more,
});

beforeEach(() => vi.clearAllMocks());

function open(props = {}) {
  const onSave = vi.fn();
  const view = render(ApiImporter, { props: { onSave, ...props } });
  const paste = async (text) => {
    await fireEvent.input(view.getByTestId('api-importer-text'), { target: { value: text } });
    await fireEvent.submit(view.getByTestId('api-importer-source'));
  };
  return { ...view, onSave, paste };
}

describe('ApiImporter', () => {
  it('creates the service with the rules still chosen, under the name given', async () => {
    readOpenApi.mockResolvedValue(draft(['GET /a 200', 'GET /b 200', 'GET /c 200']));
    const { getByTestId, onSave, paste } = open();
    await paste('openapi: 3.0.0');
    await waitFor(() => getByTestId('api-importer-draft'));
    expect(readOpenApi).toHaveBeenCalledWith('openapi: 3.0.0');
    await fireEvent.click(getByTestId('api-importer-rule-1'));
    expect(getByTestId('api-importer-count')).toHaveTextContent('2 of 3 chosen');
    await fireEvent.input(getByTestId('service-form-name-input'), { target: { value: 'animals' } });
    await fireEvent.submit(getByTestId('service-form-name-input').closest('form'));
    expect(onSave).toHaveBeenCalledTimes(1);
    const sent = onSave.mock.calls[0][0];
    expect(sent.name).toBe('animals');
    expect(sent.is_mocked).toBe(true);
    expect(sent.rules.map((r) => r.name)).toEqual(['GET /a 200', 'GET /c 200']);
  });

  it('leaves the WSDL to the real service when the rule that gives it is left out', async () => {
    const read = draft(['getOrder', '?xsd=a.xsd', '?wsdl']);
    read.service.wsdl_mode = 'mock';
    const asks = (key) => ({ source: { type: 'QueryParam', key }, operator: { type: 'Exists' } });
    read.service.rules[1].conditions.all_of = [asks('xsd')];
    read.service.rules[2].conditions.any_of = [asks('wsdl'), asks('WSDL')];
    readWsdl.mockResolvedValue(read);
    const { getByTestId, onSave, paste } = open();
    await paste('<definitions/>');
    await waitFor(() => getByTestId('api-importer-draft'));
    const save = async () => {
      await fireEvent.submit(getByTestId('service-form-name-input').closest('form'));
      return onSave.mock.lastCall[0].wsdl_mode;
    };
    expect(await save()).toBe('mock');
    await fireEvent.click(getByTestId('api-importer-rule-2'));
    expect(await save()).toBe('auto');
  });

  it('chooses none, then all', async () => {
    readOpenApi.mockResolvedValue(draft(['GET /a 200', 'GET /b 200']));
    const { getByTestId, paste } = open();
    await paste('x');
    await waitFor(() => getByTestId('api-importer-draft'));
    await fireEvent.click(getByTestId('api-importer-none-button'));
    expect(getByTestId('api-importer-rule-0')).not.toBeChecked();
    expect(getByTestId('api-importer-count')).toHaveTextContent('0 of 2 chosen');
    await fireEvent.click(getByTestId('api-importer-all-button'));
    expect(getByTestId('api-importer-rule-0')).toBeChecked();
  });

  it('says what could not be taken, with how many more there are', async () => {
    const skipped = [{ place: 'GET /a 404', reason: 'No body.' }];
    readOpenApi.mockResolvedValue(draft(['GET /a 200'], { skipped, skipped_more: 3 }));
    const { getByTestId, paste } = open();
    await paste('x');
    const said = await waitFor(() => getByTestId('api-importer-skipped'));
    expect(said).toHaveTextContent('4 remarks');
    expect(said).toHaveTextContent('GET /a 404 No body.');
    expect(said).toHaveTextContent('And 3 more.');
  });

  it('says why a document is refused, and shows no draft', async () => {
    readOpenApi.mockRejectedValue(new Error('This is not an OpenAPI 3 document.'));
    const { getByTestId, queryByTestId, paste } = open();
    await paste('x');
    await waitFor(() => expect(getByTestId('api-importer-error')).toHaveTextContent('not an OpenAPI 3 document'));
    expect(queryByTestId('api-importer-draft')).not.toBeInTheDocument();
    expect(getByTestId('api-importer-read-button')).toBeEnabled();
  });

  it('asks for a document rather than sending nothing', async () => {
    const { getByTestId, paste } = open();
    await paste('  ');
    expect(getByTestId('api-importer-error')).toHaveTextContent('Choose a file or paste');
    expect(readOpenApi).not.toHaveBeenCalled();
  });

  it('keeps the draft of the last document asked, whatever the order of the answers', async () => {
    let answerFirst;
    readOpenApi.mockImplementationOnce(() => new Promise((resolve) => (answerFirst = resolve)));
    readOpenApi.mockResolvedValueOnce(draft(['GET /second 200']));
    const { getByTestId, findByText, queryByText, paste } = open();
    await paste('first');
    const file = new File(['second'], 'second.yaml');
    await fireEvent.change(getByTestId('api-importer-file'), { target: { files: [file] } });
    await findByText('GET /second 200');
    expect(getByTestId('api-importer-text')).toHaveValue('second');
    answerFirst(draft(['GET /first 200']));
    await new Promise((resolve) => setTimeout(resolve));
    expect(queryByText('GET /first 200')).not.toBeInTheDocument();
  });

  it('reads a WSDL with the files chosen beside it, and again when asked', async () => {
    readWsdl.mockResolvedValue(draft(['getOrder']));
    const { getByTestId, queryByTestId, findByText, paste } = open();
    const chosen = [new File(['<definitions/>'], 'a.wsdl'), new File(['<schema/>'], 'b.xsd')];
    await fireEvent.change(getByTestId('api-importer-file'), { target: { files: chosen } });
    await findByText('getOrder');
    const sent = [
      { name: 'a.wsdl', text: '<definitions/>' },
      { name: 'b.xsd', text: '<schema/>' },
    ];
    expect(readWsdl).toHaveBeenLastCalledWith(sent);
    expect(getByTestId('api-importer-files')).toHaveTextContent('Read together: a.wsdl, b.xsd');
    await fireEvent.submit(getByTestId('api-importer-source'));
    expect(readWsdl).toHaveBeenCalledTimes(2);
    expect(readWsdl).toHaveBeenLastCalledWith(sent);
    // A text typed since takes the place of the files.
    await paste('<definitions name="c"/>');
    expect(readWsdl).toHaveBeenLastCalledWith([{ name: '', text: '<definitions name="c"/>' }]);
    expect(queryByTestId('api-importer-files')).not.toBeInTheDocument();
  });
});
